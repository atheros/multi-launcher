use crate::projects::git;
use crate::tr;
use anyhow::{Result, ensure};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::Stdio,
    sync::LazyLock,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileStatus {
    Added,
    Modified,
    Ignored,
}

#[derive(Default, Debug)]
pub struct Summary {
    file_status: HashMap<String, FileStatus>,
    pub changes: Vec<Change>,
    // Raw porcelain records include the staged blob IDs, even for partial staging.
    index: Vec<Vec<u8>>,
    pub blocked: bool,
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub added: usize,
    pub modified: usize,
    pub deleted: usize,
    pub untracked: usize,
    pub insertions: usize,
    pub deletions: usize,
    pub partial: bool,
}

impl Summary {
    pub fn file_status(&self, path: &str) -> Option<FileStatus> {
        self.file_status.get(path).copied().or_else(|| {
            // Git reports a matching ignored directory once for its entire subtree.
            path.match_indices('/').find_map(|(i, _)| {
                self.file_status
                    .get(&path[..=i])
                    .copied()
                    .filter(|s| *s == FileStatus::Ignored)
            })
        })
    }

    pub fn dirty(&self) -> bool {
        self.added + self.modified + self.deleted != 0
    }

    // Git's diff excludes untracked files. Bound extra disk reads per refresh.
    fn count_new(&mut self, repo: &Path, path: &[u8], budget: &mut u64) {
        let Ok(name) = std::str::from_utf8(path) else {
            self.partial = true;
            return;
        };
        let path = repo.join(name);
        let Ok(meta) = path.symlink_metadata() else {
            self.partial = true;
            return;
        };
        if !meta.is_file() || meta.len() > *budget {
            self.partial = true;
            return;
        }
        let mut bytes = vec![];
        if std::fs::File::open(path)
            .and_then(|f| f.take(meta.len()).read_to_end(&mut bytes))
            .is_err()
        {
            self.partial = true;
            return;
        }
        *budget -= bytes.len() as u64;
        if !bytes.iter().take(8000).any(|&b| b == 0) {
            self.insertions += bytes.split_inclusive(|&b| b == b'\n').count();
        }
    }
}

fn read(repo: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let output = git(repo).args(args).output()?;
    ensure!(
        output.status.success(),
        "{}",
        redact(&String::from_utf8_lossy(&output.stderr))
    );
    Ok(output.stdout)
}

pub fn summary(repo: &Path) -> Result<Summary> {
    status(repo, true, false)
}

pub fn file_summary(repo: &Path) -> Result<Summary> {
    status(repo, true, true)
}

fn status(repo: &Path, totals: bool, files: bool) -> Result<Summary> {
    let mut args = vec![
        "status",
        "--porcelain=v2",
        "--branch",
        "--ahead-behind",
        "-z",
        "-uall",
    ];
    if files {
        args.push("--ignored=matching");
    }
    let bytes = read(repo, &args)?;
    let mut result = Summary::default();
    let mut initial = false;
    let mut budget = 16 * 1024 * 1024;
    let mut fields = bytes.split(|&b| b == 0);
    while let Some(field) = fields.next() {
        if let Some(header) = field.strip_prefix(b"# ") {
            if header.starts_with(b"branch.oid ") || header.starts_with(b"branch.head ") {
                result.index.push(field.to_vec());
            }
            let header = String::from_utf8_lossy(header);
            if let Some(branch) = header.strip_prefix("branch.head ") {
                result.branch = branch.to_owned();
            } else if let Some(name) = header.strip_prefix("branch.upstream ") {
                result.upstream = Some(name.to_owned());
            } else if let Some(counts) = header.strip_prefix("branch.ab +") {
                if let Some((a, b)) = counts.split_once(" -") {
                    result.ahead = a.parse()?;
                    result.behind = b.parse()?;
                }
            } else if header == "branch.oid (initial)" {
                initial = true;
            }
        } else if let Some(path) = field.strip_prefix(b"! ") {
            if let Ok(path) = std::str::from_utf8(path) {
                result
                    .file_status
                    .insert(path.to_owned(), FileStatus::Ignored);
            }
        } else if let Some(path) = field.strip_prefix(b"? ") {
            result.added += 1;
            result.untracked += 1;
            result.push_change(path, None, false, b'?');
            if totals {
                result.count_new(repo, path, &mut budget);
            }
        } else if matches!(field.first(), Some(b'1' | b'2' | b'u')) {
            let original = if field[0] == b'2' {
                fields.next()
            } else {
                None
            };
            let xy = &field[2..4];
            if xy[0] != b'.' {
                result.index.push(field.to_vec());
                if let Some(old) = original {
                    result.index.push(old.to_vec());
                    result.blocked |= std::str::from_utf8(old).is_err();
                }
            }
            // Keep both entries when a path has staged and unstaged edits.
            let parts = match field[0] {
                b'1' => 9,
                b'2' => 10,
                _ => 11,
            };
            if let Some(path) = field.splitn(parts, |&b| b == b' ').nth(parts - 1) {
                if field[0] == b'u' {
                    result.push_change(path, None, false, b'U');
                } else {
                    for (staged, &kind) in [(false, &xy[1]), (true, &xy[0])] {
                        if kind != b'.' {
                            result.push_change(
                                path,
                                original.filter(|_| matches!(kind, b'R' | b'C')),
                                staged,
                                kind,
                            );
                        }
                    }
                }
            }
            if field[0] == b'u' {
                result.blocked = true;
                result.modified += 1;
            } else if xy.contains(&b'D') {
                result.deleted += 1;
            } else if xy.contains(&b'A') || xy.contains(&b'C') {
                result.added += 1;
                if totals
                    && initial
                    && let Some(path) = field.splitn(9, |&b| b == b' ').nth(8)
                {
                    result.count_new(repo, path, &mut budget);
                }
            } else {
                result.modified += 1;
            }
        }
    }
    if totals && !initial && result.added + result.modified + result.deleted > result.untracked {
        let diff = read(
            repo,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--numstat",
                "-z",
                "HEAD",
                "--",
            ],
        )?;
        let mut fields = diff.split(|&b| b == 0);
        while let Some(entry) = fields.next() {
            let mut stats = entry.splitn(3, |&b| b == b'\t');
            let (Some(plus), Some(minus), Some(name)) = (stats.next(), stats.next(), stats.next())
            else {
                continue;
            };
            if name.is_empty() {
                fields.next();
                fields.next();
            }
            if plus != b"-" {
                result.insertions += std::str::from_utf8(plus)?.parse::<usize>()?;
                result.deletions += std::str::from_utf8(minus)?.parse::<usize>()?;
            }
        }
    }
    if files {
        for change in &result.changes {
            let state = result
                .file_status
                .entry(change.path.clone())
                .or_insert(FileStatus::Modified);
            if matches!(change.kind, '?' | 'A' | 'C') {
                *state = FileStatus::Added;
            }
        }
    }
    result.changes.sort_by(|a, b| {
        (a.kind == '?', &a.path, !a.staged).cmp(&(b.kind == '?', &b.path, !b.staged))
    });
    Ok(result)
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Action {
    Fetch,
    Pull,
    Push,
    Toggle(Vec<Change>),
    Commit { message: String, push: bool },
}

impl Action {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Fetch => "Fetch",
            Self::Pull => "Pull",
            Self::Push => "Push",
            Self::Toggle(files) if files.first().is_some_and(|c| c.staged) => tr("Unstage"),
            Self::Toggle(_) => tr("Stage"),
            Self::Commit { push: true, .. } => tr("Commit and push"),
            Self::Commit { .. } => tr("Commit"),
        }
    }
}

fn redact(text: &str) -> String {
    static CREDENTIALS: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(://)[^/\s]+@").unwrap());
    CREDENTIALS.replace_all(text, "$1…@").trim().to_owned()
}

pub enum Output {
    Text(String),
    Exit(i32),
}

impl From<String> for Output {
    fn from(text: String) -> Self {
        Self::Text(text.chars().take(2048).collect())
    }
}

fn stream(reader: impl Read, tx: &async_channel::Sender<Output>) -> std::io::Result<()> {
    for line in BufReader::new(reader).split(b'\n') {
        let bytes = line?;
        let line = String::from_utf8_lossy(&bytes);
        // Git emits many intermediate progress frames separated by carriage returns.
        if let Some(last) = line.rsplit('\r').find(|s| !s.is_empty()) {
            let _ = tx.send_blocking(redact(last).into());
        }
    }
    Ok(())
}

#[derive(Debug)]
pub enum Outcome {
    Complete,
    PushFailed(anyhow::Error),
}

pub fn run(
    repo: &Path,
    action: Action,
    expected: Option<&Summary>,
    tx: &async_channel::Sender<Output>,
) -> Result<Outcome> {
    if matches!(action, Action::Toggle(_) | Action::Commit { .. }) {
        let mut cmd = git(repo);
        let current = status(repo, false, false)?;
        ensure!(
            expected.is_some_and(|s| s.index == current.index),
            tr("The branch or index changed. Review the refreshed list and retry.")
        );
        ensure!(
            !current.blocked,
            tr("Resolve conflicts or unsupported paths in Git first")
        );
        match action {
            Action::Toggle(files) => {
                let Some(first) = files.first() else {
                    anyhow::bail!(tr("No files selected"))
                };
                let available: std::collections::HashSet<_> = current.changes.iter().collect();
                ensure!(
                    files
                        .iter()
                        .all(|c| c.staged == first.staged && available.contains(c)),
                    tr("File status changed. Review and retry.")
                );
                cmd.arg("--literal-pathspecs");
                if first.staged {
                    // Path-limited reset also works before the first commit.
                    cmd.args(["reset", "-q"]);
                } else if files.iter().all(|c| c.kind != '?') {
                    // A deleted file may have been replaced by an untracked directory.
                    cmd.args(["add", "--update"]);
                } else {
                    cmd.arg("add");
                }
                // One index update, restricted to the displayed paths even for large groups.
                let mut paths = tempfile::NamedTempFile::new()?;
                for change in files {
                    if change.kind == 'R'
                        && let Some(old) = change.original
                    {
                        write!(paths, "{old}\0")?;
                    }
                    write!(paths, "{}\0", change.path)?;
                }
                cmd.arg("--pathspec-file-nul")
                    .arg(format!("--pathspec-from-file={}", paths.path().display()));
                execute(cmd, tx)?;
            }
            Action::Commit { message, push } => {
                ensure!(!message.trim().is_empty(), tr("Enter a commit message"));
                ensure!(
                    current.changes.iter().any(|c| c.staged),
                    tr("No staged changes")
                );
                if push {
                    ensure!(
                        current.upstream.is_some()
                            && expected.is_some_and(|s| s.upstream == current.upstream),
                        tr("Upstream missing or changed. Review the refreshed branch and retry.")
                    );
                }
                cmd.args(["commit", "-m", message.trim()]);
                execute(cmd, tx)?;
                if push {
                    let _ = tx.send_blocking(
                        tr("Committed locally. Starting git push…")
                            .to_owned()
                            .into(),
                    );
                    if let Err(error) = remote(repo, Action::Push, expected, tx) {
                        return Ok(Outcome::PushFailed(error));
                    }
                }
            }
            _ => unreachable!(),
        }
    } else {
        remote(repo, action, expected, tx)?;
    }
    Ok(Outcome::Complete)
}

fn remote(
    repo: &Path,
    action: Action,
    expected: Option<&Summary>,
    tx: &async_channel::Sender<Output>,
) -> Result<()> {
    let mut cmd = git(repo);
    if std::env::var_os("GIT_SSH_COMMAND").is_none()
        && std::env::var_os("GIT_SSH").is_none()
        && !git(repo)
            .args(["config", "--get", "core.sshCommand"])
            .output()?
            .status
            .success()
    {
        cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
    if action == Action::Fetch {
        cmd.args(["fetch", "--progress", "--no-recurse-submodules"]);
    } else {
        // Recheck the target at click time. Never use push.default or a wildcard push refspec.
        let head = read(repo, &["symbolic-ref", "HEAD"])?;
        let local = std::str::from_utf8(&head)?.trim();
        let branch = local
            .strip_prefix("refs/heads/")
            .ok_or_else(|| anyhow::anyhow!(tr("No branch checked out")))?;
        let target = read(
            repo,
            &[
                "for-each-ref",
                "--format=%(upstream:short)%00%(upstream:remotename)%00%(upstream:remoteref)",
                local,
            ],
        )?;
        let mut fields = std::str::from_utf8(&target)?.trim_end().split('\0');
        let upstream = fields.next().unwrap_or_default();
        let remote = fields.next().unwrap_or_default();
        let dest = fields.next().unwrap_or_default();
        ensure!(
            !upstream.is_empty() && !remote.is_empty() && dest.starts_with("refs/heads/"),
            tr("No upstream branch configured")
        );
        if let Some(s) = expected {
            ensure!(
                s.branch == branch && s.upstream.as_deref() == Some(upstream),
                tr("Branch or upstream changed. Check the refreshed toolbar and retry.")
            );
        }
        let _ = tx.send_blocking(format!("{branch} · {upstream}").into());
        if action == Action::Pull {
            cmd.args([
                "pull",
                "--ff-only",
                "--no-rebase",
                "--no-autostash",
                "--no-recurse-submodules",
                "--progress",
                "--",
                remote,
                dest,
            ]);
        } else if action == Action::Push {
            ensure!(remote != ".", tr("Push requires a remote upstream"));
            cmd.args([
                "push",
                "--no-follow-tags",
                "--recurse-submodules=no",
                "--progress",
                "--",
                remote,
                &format!("{local}:{dest}"),
            ]);
        }
    }
    execute(cmd, tx)
}

fn execute(mut cmd: std::process::Command, tx: &async_channel::Sender<Output>) -> Result<()> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    std::thread::scope(|scope| {
        let out = scope.spawn(|| stream(stdout, tx));
        let err = stream(stderr, tx);
        let status = child.wait()?;
        out.join().unwrap()?;
        err?;
        if let Some(code) = status.code() {
            let _ = tx.send_blocking(Output::Exit(code));
        }
        ensure!(status.success(), "Git {status}");
        Ok(())
    })
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct Change {
    pub path: String,
    pub original: Option<String>,
    pub staged: bool,
    pub kind: char,
}

impl Summary {
    fn push_change(&mut self, path: &[u8], original: Option<&[u8]>, staged: bool, kind: u8) {
        let Ok(path) = std::str::from_utf8(path) else {
            self.partial = true;
            self.blocked |= staged;
            return;
        };
        self.changes.push(Change {
            path: path.into(),
            original: original
                .and_then(|s| std::str::from_utf8(s).ok())
                .map(str::to_owned),
            staged,
            kind: kind as char,
        });
    }
}

pub fn patch(repo: &Path, change: &Change) -> Result<String> {
    let mut cmd = git(repo);
    cmd.args([
        "--literal-pathspecs",
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--unified=20",
    ]);
    if change.kind == '?' {
        cmd.args(["--no-index", "--", "/dev/null", &change.path]);
    } else {
        if change.staged {
            cmd.arg("--cached");
        }
        cmd.arg("--");
        if let Some(old) = &change.original {
            cmd.arg(old);
        }
        cmd.arg(&change.path);
    }
    const LIMIT: u64 = 4 * 1024 * 1024;
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let mut bytes = vec![];
    let result = child
        .stdout
        .take()
        .unwrap()
        .take(LIMIT + 1)
        .read_to_end(&mut bytes);
    if bytes.len() as u64 > LIMIT {
        let _ = child.kill();
    }
    let status = child.wait()?;
    result?;
    ensure!(
        bytes.len() as u64 <= LIMIT,
        tr("Patch exceeds the 4 MiB preview limit")
    );
    ensure!(
        status.success() || (change.kind == '?' && status.code() == Some(1)),
        tr("Git could not read this change")
    );
    Ok(String::from_utf8(bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn exec(dir: &Path, args: &[&str]) -> String {
        let out = git(dir)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgSign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?} · {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn commit(dir: &Path, file: &str, content: &str) {
        fs::write(dir.join(file), content).unwrap();
        exec(dir, &["add", file]);
        exec(dir, &["commit", "-m", file]);
    }

    #[test]
    fn staged_unstaged_and_untracked_worktree_totals() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path();
        exec(repo, &["init", "-b", "main"]);
        commit(repo, "keep", "first\nsecond\n");
        commit(repo, "remove", "third\n");
        fs::write(repo.join("keep"), "first\nstaged\n").unwrap();
        fs::write(repo.join("new file"), "new\n").unwrap();
        exec(repo, &["add", "."]);
        fs::write(repo.join("keep"), "first\nfinal\n").unwrap();
        fs::remove_file(repo.join("remove")).unwrap();
        fs::write(repo.join("untracked"), "last\ntwo").unwrap();
        fs::write(repo.join("binary"), b"a\0b").unwrap();
        let s = summary(repo).unwrap();
        assert_eq!((s.added, s.modified, s.deleted, s.untracked), (3, 1, 1, 2));
        assert_eq!((s.insertions, s.deletions), (4, 2));
        assert!(s.upstream.is_none());
        assert_eq!(s.changes.len(), 6);
        for change in &s.changes {
            let text = patch(repo, change).unwrap();
            let files = gpui_component::diff::DiffFile::parse(&text).unwrap();
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].path().as_ref() as &str, change.path);
            match change.path.as_str() {
                "keep" if change.staged => assert!(text.contains("-second\n+staged")),
                "keep" => assert!(text.contains("-staged\n+final")),
                "untracked" => assert_eq!(files[0].additions(), 2),
                "binary" => assert!(files[0].is_binary()),
                _ => {}
            }
        }
        assert!(run(repo, Action::Push, None, &async_channel::unbounded().0).is_err());
    }

    #[test]
    fn file_tree_and_rename_use_literal_paths() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path();
        exec(repo, &["init", "-b", "main"]);
        commit(repo, "old name", "source\n");
        exec(repo, &["mv", "old name", "new [1]"]);
        fs::write(repo.join("skip"), "ignored").unwrap();
        fs::write(repo.join("new 1"), "untracked").unwrap();
        fs::create_dir(repo.join("cache")).unwrap();
        fs::write(repo.join("cache/ignored"), "x").unwrap();
        fs::write(repo.join(".gitignore"), "skip\ncache/\n").unwrap();
        let s = file_summary(repo).unwrap();
        assert_eq!(s.file_status("skip"), Some(FileStatus::Ignored));
        assert_eq!(s.file_status("cache/ignored"), Some(FileStatus::Ignored));
        assert_eq!(s.file_status("new 1"), Some(FileStatus::Added));
        assert_eq!(s.file_status("new [1]"), Some(FileStatus::Modified));
        assert_eq!(s.changes, summary(repo).unwrap().changes);
        assert_eq!(s.file_status(".gitignore"), Some(FileStatus::Added));
        assert_eq!(s.file_status("cache2/clean"), None);
        let change = s.changes.iter().find(|c| c.staged).unwrap();
        assert_eq!(change.original.as_deref(), Some("old name"));
        assert_eq!(change.path, "new [1]");
        let text = patch(repo, change).unwrap();
        assert!(text.contains("rename from old name"));
        assert_eq!(
            gpui_component::diff::DiffFile::parse(&text).unwrap().len(),
            1
        );
    }

    #[test]
    fn stage_unstage_and_commit_only_the_reviewed_index() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path();
        exec(repo, &["init", "-b", "main"]);
        configure_author(repo);
        let (tx, _) = async_channel::unbounded();
        fs::write(repo.join("track [1]"), "saved").unwrap();
        fs::write(repo.join("track 1"), "other").unwrap();
        let toggle = || {
            let s = summary(repo).unwrap();
            let change = s.changes.iter().find(|c| c.path == "track [1]").unwrap();
            run(repo, Action::Toggle(vec![change.clone()]), Some(&s), &tx).unwrap();
        };
        toggle();
        assert_eq!(
            exec(repo, &["diff", "--cached", "--name-only"]),
            "track [1]"
        );
        toggle();
        assert!(exec(repo, &["diff", "--cached", "--name-only"]).is_empty());
        toggle();
        fs::write(repo.join("track [1]"), "draft").unwrap();
        let reviewed = summary(repo).unwrap();
        let save = |message: &str, push| {
            run(
                repo,
                Action::Commit {
                    message: message.into(),
                    push,
                },
                Some(&reviewed),
                &tx,
            )
        };
        assert!(save(" ", false).is_err());
        assert!(save("missing upstream", true).is_err());
        assert!(matches!(
            save("First track\n\nDetails", false),
            Ok(Outcome::Complete)
        ));
        assert_eq!(exec(repo, &["show", "HEAD:track [1]"]), "saved");
        assert_eq!(fs::read_to_string(repo.join("track [1]")).unwrap(), "draft");
        assert_eq!(
            exec(repo, &["log", "-1", "--format=%B"]),
            "First track\n\nDetails"
        );
        assert_eq!(exec(repo, &["ls-files"]), "track [1]");
        toggle();
        let stale = summary(repo).unwrap();
        fs::write(repo.join("track [1]"), "changed externally").unwrap();
        exec(repo, &["add", "--", "track [1]"]);
        assert!(
            run(
                repo,
                Action::Commit {
                    message: "stale".into(),
                    push: false
                },
                Some(&stale),
                &tx
            )
            .is_err()
        );
        assert_eq!(exec(repo, &["rev-list", "--count", "HEAD"]), "1");
    }

    fn configure_author(repo: &Path) {
        exec(repo, &["config", "user.name", "Test"]);
        exec(repo, &["config", "user.email", "test@example.invalid"]);
        exec(repo, &["config", "commit.gpgSign", "false"]);
    }

    #[test]
    fn stage_group_limits_paths_and_unstages_renames() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path();
        exec(repo, &["init", "-b", "main"]);
        commit(repo, "one", "one");
        commit(repo, "two", "two");
        exec(repo, &["mv", "one", "new [1]"]);
        let (tx, _) = async_channel::unbounded();
        let toggle = |staged: bool| {
            let s = summary(repo).unwrap();
            let group = s
                .changes
                .iter()
                .filter(|c| c.staged == staged && c.kind != '?')
                .cloned()
                .collect();
            run(repo, Action::Toggle(group), Some(&s), &tx).unwrap();
        };
        toggle(true);
        assert!(exec(repo, &["diff", "--cached", "--name-only"]).is_empty());
        fs::write(repo.join("two"), "second").unwrap();
        toggle(false);
        assert_eq!(exec(repo, &["diff", "--cached", "--name-only"]), "one\ntwo");
        assert_eq!(summary(repo).unwrap().untracked, 1);
        toggle(true);
        assert!(exec(repo, &["diff", "--cached", "--name-only"]).is_empty());
        assert!(repo.join("new [1]").exists());
    }

    #[test]
    fn commit_and_push_keeps_local_commit_on_rejection() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("player");
        let origin = temp.path().join("origin.git");
        exec(temp.path(), &["init", "-b", "main", "player"]);
        configure_author(&repo);
        commit(&repo, "track", "first");
        exec(temp.path(), &["clone", "--bare", "player", "origin.git"]);
        exec(&repo, &["remote", "add", "origin", "../origin.git"]);
        exec(&repo, &["push", "-u", "origin", "main"]);
        exec(&repo, &["branch", "-m", "work"]);
        let (tx, _) = async_channel::unbounded();
        let publish = |text: &str| {
            fs::write(repo.join("track"), text).unwrap();
            exec(&repo, &["add", "track"]);
            run(
                &repo,
                Action::Commit {
                    message: text.into(),
                    push: true,
                },
                Some(&summary(&repo).unwrap()),
                &tx,
            )
        };
        assert!(matches!(publish("second"), Ok(Outcome::Complete)));
        assert_eq!(exec(&origin, &["show", "main:track"]), "second");
        exec(&origin, &["config", "receive.hideRefs", "refs/heads/main"]);
        assert!(matches!(publish("third"), Ok(Outcome::PushFailed(_))));
        assert_eq!(exec(&repo, &["show", "HEAD:track"]), "third");
        assert_eq!(exec(&origin, &["show", "main:track"]), "second");
        assert_eq!(summary(&repo).unwrap().ahead, 1);
    }

    #[test]
    fn fast_forward_only_and_explicit_upstream_push() {
        let temp = tempfile::tempdir().unwrap();
        let other = temp.path().join("other");
        let local = temp.path().join("local");
        exec(temp.path(), &["init", "-b", "main", "other"]);
        commit(&other, "file", "v1");
        exec(temp.path(), &["clone", "--bare", "other", "origin.git"]);
        exec(&other, &["remote", "add", "origin", "../origin.git"]);
        exec(temp.path(), &["clone", "origin.git", "local"]);
        exec(&local, &["branch", "-m", "work"]);
        exec(&local, &["config", "pull.rebase", "true"]);
        exec(&local, &["config", "merge.autoStash", "true"]);
        let (tx, rx) = async_channel::unbounded();
        let expected = summary(&local).unwrap();
        let action = |a| run(&local, a, Some(&expected), &tx);
        commit(&other, "file", "v2");
        exec(&other, &["push", "origin", "main"]);
        action(Action::Fetch).unwrap();
        assert_eq!(summary(&local).unwrap().behind, 1);
        fs::write(local.join("file"), "my edit").unwrap();
        assert!(action(Action::Pull).is_err());
        assert_eq!(fs::read_to_string(local.join("file")).unwrap(), "my edit");
        assert_eq!(exec(&local, &["stash", "list"]), "");
        fs::write(local.join("file"), "v1").unwrap();
        fs::write(local.join("untracked"), "local").unwrap();
        action(Action::Pull).unwrap();
        assert_eq!(fs::read_to_string(local.join("file")).unwrap(), "v2");
        assert_eq!(
            fs::read_to_string(local.join("untracked")).unwrap(),
            "local"
        );
        commit(&local, "publish", "pushed");
        assert_eq!(summary(&local).unwrap().ahead, 1);
        assert!(
            run(
                &local,
                Action::Push,
                Some(&Summary {
                    branch: "old".into(),
                    ..Default::default()
                }),
                &tx
            )
            .is_err()
        );
        action(Action::Push).unwrap();
        let origin = temp.path().join("origin.git");
        assert_eq!(
            exec(&origin, &["rev-parse", "main"]),
            exec(&local, &["rev-parse", "work"])
        );
        exec(&other, &["pull", "--ff-only", "origin", "main"]);
        commit(&other, "remote", "remote only");
        exec(&other, &["push", "origin", "main"]);
        commit(&local, "local", "local only");
        let before = exec(&local, &["rev-parse", "HEAD"]);
        assert!(action(Action::Pull).is_err());
        assert!(action(Action::Push).is_err());
        assert_eq!(exec(&local, &["rev-parse", "HEAD"]), before);
        assert_eq!(
            exec(&origin, &["rev-parse", "main"]),
            exec(&other, &["rev-parse", "main"])
        );
        assert!(!local.join(".git/MERGE_HEAD").exists());
        let s = summary(&local).unwrap();
        assert_eq!((s.ahead, s.behind), (1, 1));
        assert!(!rx.is_empty());
    }
}
