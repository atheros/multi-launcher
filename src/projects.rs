use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Serialize, Deserialize, Default)]
pub struct Workspace {
    #[serde(default)]
    pub language: String,
    #[serde(default, skip_serializing_if = "crate::shortcuts::Overrides::is_empty")]
    pub shortcuts: crate::shortcuts::Overrides,
    /// None follows the operating system.
    #[serde(default)]
    pub theme: Option<gpui_component::ThemeMode>,
    // Workspaces saved before onboarding was added are already configured.
    #[serde(default)]
    pub setup_pending: bool,
    pub roots: Vec<PathBuf>,
    pub active: BTreeSet<PathBuf>,
    #[serde(default)]
    pub editor: String,
    #[serde(default)]
    pub shell: String,
    #[serde(default)]
    pub package_resolution: crate::environment::Mode,
    #[serde(default)]
    pub trusted_profiles: BTreeSet<String>,
    #[serde(default)]
    pub start_all: bool,
    #[serde(default)]
    pub font_size: Option<u8>,
    #[serde(default)]
    pub disable_autosave: bool,
    #[serde(default)]
    pub hide_exit_codes: bool,
    #[serde(default)]
    pub autosave_delay_ms: Option<u64>,
}

impl Workspace {
    pub const AUTOSAVE_RANGE: std::ops::RangeInclusive<u64> = 100..=60_000;

    pub fn autosave_delay_ms(&self) -> u64 {
        self.autosave_delay_ms
            .filter(|ms| Self::AUTOSAVE_RANGE.contains(ms))
            .unwrap_or(1000)
    }

    pub(crate) fn file() -> PathBuf {
        #[cfg(debug_assertions)]
        if let Some(dir) = std::env::var_os("MULTI_LAUNCHER_DEV_CONFIG") {
            return PathBuf::from(dir).join("workspace.json");
        }
        dirs::config_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("multi-launcher/workspace.json")
    }

    pub fn load() -> Self {
        let args: Vec<_> = std::env::args_os()
            .skip(1)
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .map(|p| std::path::absolute(&p).unwrap_or(p))
            .collect();
        if !args.is_empty() {
            let preferences = fs::read(Self::file())
                .ok()
                .and_then(|data| serde_json::from_slice::<Self>(&data).ok())
                .unwrap_or_default();
            return Self {
                roots: args,
                language: preferences.language,
                package_resolution: preferences.package_resolution,
                shortcuts: preferences.shortcuts,
                theme: preferences.theme,
                disable_autosave: preferences.disable_autosave,
                hide_exit_codes: preferences.hide_exit_codes,
                autosave_delay_ms: preferences.autosave_delay_ms,
                ..Default::default()
            };
        }
        let path = Self::file();
        if let Ok(data) = fs::read(&path) {
            if let Ok(workspace) = serde_json::from_slice(&data) {
                return workspace;
            }
        }
        let here = std::env::current_dir().unwrap_or_default();
        let roots = here
            .ancestors()
            .find(|p| p.join(".git").exists())
            .map(Path::to_owned)
            .into_iter()
            .collect();
        Self {
            roots,
            setup_pending: true,
            start_all: true,
            ..Default::default()
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        if std::env::args_os().len() > 1 {
            return Ok(());
        }
        let path = Self::file();
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Project {
    pub path: PathBuf,
    pub repo: PathBuf,
    pub name: String,
    pub has_package: bool,
}

pub fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

#[derive(Default)]
pub struct Scan {
    pub roots: Vec<PathBuf>,
    pub folders: Vec<PathBuf>,
    pub projects: Vec<Project>,
    pub errors: usize,
}

pub fn discover(mut roots: Vec<PathBuf>) -> Scan {
    use std::{
        sync::atomic::{AtomicUsize, Ordering::Relaxed},
        thread,
    };
    // Walk overlapping roots once, assigning packages to their nearest repo.
    roots.sort();
    roots.dedup();
    let mut top = Vec::new();
    for path in roots {
        if !top.iter().any(|parent: &PathBuf| path.starts_with(parent)) {
            top.push(path);
        }
    }
    if top.is_empty() {
        return Scan::default();
    }
    let pending = AtomicUsize::new(top.len());
    let (tx, rx) = async_channel::unbounded();
    for root in &top {
        tx.try_send((root.clone(), None, true)).unwrap();
    }
    let mut found = Vec::new();
    let mut folders = Vec::new();
    let mut errors = 0;
    thread::scope(|scope| {
        let workers = thread::available_parallelism().map_or(2, |n| n.get().min(6));
        let tasks = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut local = vec![];
                    let mut failed = 0;
                    let mut dirs = Vec::new();
                    while let Ok((path, repo, root)) = rx.recv_blocking() {
                        match scan_dir(path, repo, &mut local) {
                            Ok((children, repo)) => {
                                if root && repo.is_none() {
                                    dirs.extend(children.iter().cloned());
                                }
                                pending.fetch_add(children.len(), Relaxed);
                                for child in children {
                                    tx.try_send((child, repo.clone(), false)).unwrap();
                                }
                            }
                            Err(_) => failed += 1,
                        }
                        // Count both queued and in-flight folders so the final worker
                        // wakes its peers even when all remaining leaves are empty.
                        if pending.fetch_sub(1, Relaxed) == 1 {
                            tx.close();
                        }
                    }
                    (local, dirs, failed)
                })
            })
            .collect::<Vec<_>>();
        for task in tasks {
            let (batch, dirs, failed) = task.join().unwrap();
            folders.extend(dirs);
            found.extend(batch);
            errors += failed;
        }
    });
    found.sort_by_cached_key(|p| {
        (
            name(&p.repo).to_lowercase(),
            p.repo.clone(),
            p.repo != p.path,
            p.name.to_lowercase(),
            p.path.clone(),
        )
    });
    Scan {
        roots: top,
        folders,
        projects: found,
        errors,
    }
}

fn scan_dir(
    path: PathBuf,
    mut repo: Option<PathBuf>,
    found: &mut Vec<Project>,
) -> std::io::Result<(Vec<PathBuf>, Option<PathBuf>)> {
    let entries = fs::read_dir(&path)?;
    let mut children = Vec::new();
    let mut package = false;
    let mut configured = false;
    for entry in entries.flatten() {
        let file = entry.file_name();
        if file == ".git" {
            repo = Some(path.clone());
            continue;
        }
        if (file == crate::profiles::SHARED || file == crate::profiles::LOCAL)
            && entry.file_type().is_ok_and(|t| t.is_file())
        {
            configured = true;
            continue;
        }
        if file == "package.json" {
            package = true;
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_dir() || kind.is_symlink() {
            continue;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::FileTypeExt;
            if kind.is_symlink_dir()
                || entry.metadata().is_ok_and(|m| {
                    use std::os::windows::fs::MetadataExt;
                    m.file_attributes() & 0x400 != 0
                })
            {
                continue;
            }
        }
        if matches!(
            file.to_str(),
            Some(
                "node_modules"
                    | "target"
                    | "dist"
                    | "build"
                    | "coverage"
                    | ".cache"
                    | ".turbo"
                    | ".next"
                    | ".nuxt"
                    | ".idea"
                    | ".venv"
                    | ".yarn"
                    | ".pnpm-store"
                    | "vendor"
                    | ".gradle"
                    | "Library"
                    | "DerivedData"
                    | ".godot"
                    | "__pycache__"
            )
        ) {
            continue;
        }
        children.push(entry.path());
    }
    if let Some(root) = &repo {
        if path == *root || package || configured {
            let label = if path == *root {
                name(root)
            } else {
                format!("{}:{}", name(root), name(&path))
            };
            found.push(Project {
                path: path.clone(),
                repo: root.clone(),
                name: label,
                has_package: package,
            });
        }
    }
    Ok((children, repo))
}

pub fn git(path: &Path) -> Command {
    let mut git = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        git.creation_flags(0x08000000);
    }
    git.current_dir(path)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GCM_INTERACTIVE", "never")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .arg("--no-optional-locks");
    git
}

pub fn dirty(path: &Path) -> Option<bool> {
    let out = git(path)
        .args(["status", "--porcelain=v1", "-unormal"])
        .output()
        .ok()?;
    out.status.success().then_some(!out.stdout.is_empty())
}

// Only retain a public browser URL. Never pass a raw remote (possibly
// containing credentials or a non-web protocol) to the system browser.
fn github_url(remote: &str) -> Option<String> {
    let path = if let Some((scheme, rest)) = remote.split_once("://") {
        if !matches!(scheme, "git" | "ssh" | "http" | "https") {
            return None;
        }
        let (authority, path) = rest.split_once('/')?;
        let host = authority.rsplit('@').next()?;
        let host = host
            .strip_suffix(":22")
            .or_else(|| host.strip_suffix(":443"))
            .unwrap_or(host);
        if !host.eq_ignore_ascii_case("github.com") && !host.eq_ignore_ascii_case("ssh.github.com")
        {
            return None;
        }
        path
    } else {
        let (host, path) = remote.split_once(':')?;
        if !host
            .strip_prefix("git@")
            .unwrap_or(host)
            .eq_ignore_ascii_case("github.com")
        {
            return None;
        }
        path
    };
    let path = path.trim_end_matches('/');
    let (owner, repo) = path.strip_suffix(".git").unwrap_or(path).split_once('/')?;
    for part in [owner, repo] {
        if matches!(part, "" | "." | "..")
            || !part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return None;
        }
    }
    Some(format!("https://github.com/{owner}/{repo}"))
}

pub fn remotes(path: &Path) -> Vec<(String, String)> {
    let Ok(out) = git(path)
        .args([
            "config",
            "--local",
            "--null",
            "--get-regexp",
            r"^remote\..*\.url$",
        ])
        .output()
    else {
        return vec![];
    };
    parse_remotes(&String::from_utf8_lossy(&out.stdout))
}

fn parse_remotes(config: &str) -> Vec<(String, String)> {
    let mut urls = std::collections::BTreeMap::new();
    for entry in config.split('\0') {
        let Some((key, value)) = entry.split_once('\n') else {
            continue;
        };
        let Some(name) = key
            .strip_prefix("remote.")
            .and_then(|s| s.strip_suffix(".url"))
        else {
            continue;
        };
        if value.is_empty() || value.contains(char::is_control) {
            continue;
        }
        // Don't put embedded HTTP credentials on the clipboard.
        let mut url = value.to_owned();
        if let Some((scheme, rest)) = value.split_once("://")
            && matches!(scheme, "http" | "https")
            && let Some((host, path)) = rest.split_once('/')
            && let Some((_, host)) = host.rsplit_once('@')
        {
            url = format!("{scheme}://{host}/{path}");
        }
        urls.entry(name.to_owned()).or_insert(url);
    }
    urls.into_iter().collect()
}

pub fn github(path: &Path) -> Option<String> {
    let urls = remotes(path);
    origin_github(&urls).or_else(|| urls.iter().find_map(|(_, url)| github_url(url)))
}

pub fn origin_github(urls: &[(String, String)]) -> Option<String> {
    urls.iter()
        .find(|(name, _)| name == "origin")
        .and_then(|(_, url)| github_url(url))
}

#[cfg(test)]
mod tests {
    #[test]
    fn autosave_delay_defaults_and_round_trips() {
        let mut w: super::Workspace = serde_json::from_str(r#"{"roots":[],"active":[]}"#).unwrap();
        assert_eq!(w.autosave_delay_ms(), 1000);
        for ms in [0, 100, 750, 60_000, 60_001] {
            w.autosave_delay_ms = Some(ms);
            let saved = serde_json::to_vec(&w).unwrap();
            let restored: super::Workspace = serde_json::from_slice(&saved).unwrap();
            assert_eq!(
                restored.autosave_delay_ms(),
                if matches!(ms, 0 | 60_001) { 1000 } else { ms }
            );
        }
    }

    #[test]
    fn setup_state_preserves_existing_workspaces() {
        let mut workspace: super::Workspace =
            serde_json::from_str(r#"{"roots":[],"active":[]}"#).unwrap();
        assert!(!workspace.setup_pending);
        assert_eq!(workspace.theme, None);
        workspace.theme = Some(gpui_component::ThemeMode::Dark);
        workspace.setup_pending = true;
        let saved = serde_json::to_vec(&workspace).unwrap();
        assert_eq!(
            serde_json::from_slice::<super::Workspace>(&saved)
                .unwrap()
                .theme,
            workspace.theme
        );
        assert!(
            serde_json::from_slice::<super::Workspace>(&saved)
                .unwrap()
                .setup_pending
        );
    }
    use super::*;
    #[test]
    fn nested_and_overlapping() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("games/repo");
        for rel in [
            ".git",
            "packages/web",
            "node_modules/demo",
            ".cache/nested/.git",
            "child",
        ] {
            fs::create_dir_all(root.join(rel)).unwrap();
        }
        fs::write(root.join("child/.git"), "gitdir: target").unwrap();
        for rel in ["packages/web", "node_modules/demo"] {
            fs::write(
                root.join(rel).join("package.json"),
                r#"{"scripts":{"dev":"vite","build":"tsc"}}"#,
            )
            .unwrap();
        }
        let scan = discover(vec![root.clone(), tmp.path().to_owned()]);
        assert_eq!(scan.errors, 0);
        let found = scan.projects;
        assert_eq!(
            found.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["child", "repo", "repo:web"]
        );
        assert_eq!(
            crate::package::load(&found[2].path).unwrap().tasks[0]
                .0
                .to_string(),
            "dev"
        );
        fs::write(found[2].path.join("package.json"), "{}").unwrap();
        assert_eq!(crate::package::load(&found[2].path).unwrap().tasks.len(), 1);
    }

    #[test]
    fn copy_remotes_by_name_without_web_credentials() {
        let urls = parse_remotes(
            "remote.up.stream.url\ngit@github.com:x/y.git\0remote.origin.url\nhttps://me:secret@example.com/a.git\0remote.origin.url\nother\0",
        );
        assert_eq!(
            urls,
            vec![
                ("origin".into(), "https://example.com/a.git".into()),
                ("up.stream".into(), "git@github.com:x/y.git".into())
            ]
        );
        assert_eq!(origin_github(&urls), None);
        assert!(
            origin_github(&parse_remotes(
                "remote.origin.url\ngit@github.com:x/y.git\0"
            ))
            .is_some()
        );
    }

    #[test]
    fn github_browser_links() {
        for remote in [
            "git@github.com:org/demo.git",
            "ssh://git@github.com/org/demo.git",
            "https://user:token@github.com/org/demo/",
            "ssh://git@ssh.github.com:443/org/demo.git",
        ] {
            assert_eq!(
                github_url(remote).as_deref(),
                Some("https://github.com/org/demo")
            );
        }
        for remote in [
            "https://github.com.fake/org/demo",
            "https://github.com@fake.com/a/b",
            "https://github.com/org/demo?token=x",
            "git@elsewhere.com:a/b",
            "https://github.com/../demo",
            "../local",
        ] {
            assert!(github_url(remote).is_none());
        }
    }
}
