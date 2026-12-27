//! Three-way review uses the editor's last successful save as its base.
//! Git only sees temporary snapshots. Nothing here changes the working tree.
use super::*;
use gpui_component::diff::DiffEvent;

pub enum Proposal {
    Clean(String),
    Conflicts,
    Unavailable(String),
}

pub struct Comparison {
    pub disk: String,
    pub external: DiffFile,
    pub merged: Option<DiffFile>,
    pub proposal: Proposal,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Editor,
    External,
    Merge,
}

pub struct Review {
    pub disk: String,
    pub external: Entity<DiffState>,
    pub merged: Option<Entity<DiffState>>,
    pub proposal: Proposal,
    pub page: Page,
}

impl Review {
    pub fn new(comparison: Comparison, manual: bool, cx: &mut Context<Launcher>) -> Self {
        let Comparison {
            disk,
            external,
            merged,
            proposal,
        } = comparison;
        let external = cx.new(|cx| DiffState::new([external], cx));
        let merged = merged.map(|file| {
            let state = cx.new(|cx| DiffState::new([file], cx));
            cx.subscribe(&state, |_, _, event: &DiffEvent, cx| {
                if matches!(event, DiffEvent::ConflictResolved(..)) {
                    cx.notify();
                }
            })
            .detach();
            state
        });
        Self {
            disk,
            external,
            merged,
            proposal,
            page: if manual { Page::External } else { Page::Editor },
        }
    }

    pub fn unresolved(&self, cx: &App) -> usize {
        let Some(state) = &self.merged else { return 0 };
        let state = state.read(cx);
        let file = &state.files()[0];
        (0..file.conflicts().len())
            .filter(|&i| state.conflict_resolution(file.path(), i).is_none())
            .count()
    }

    pub fn result(&self, cx: &App) -> Option<String> {
        match &self.proposal {
            Proposal::Clean(text) => Some(text.clone()),
            Proposal::Conflicts => {
                let state = self.merged.as_ref()?.read(cx);
                state.resolved_text(state.files()[0].path())
            }
            Proposal::Unavailable(_) => None,
        }
    }
}

fn compare(name: &str, before: &str, after: &str) -> Result<DiffFile> {
    if before == after {
        return Ok(DiffFile::unchanged(name.to_owned(), after));
    }
    // Keep user-controlled paths out of patch headers, including tabs and newlines.
    let patch = similar::TextDiff::configure()
        .timeout(Duration::from_millis(750))
        .diff_lines(before, after)
        .unified_diff()
        .context_radius(12)
        .header("a/file", "b/file")
        .to_string();
    let language = Path::new(name)
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("text");
    let file = DiffFile::parse(&patch)
        .map_err(|e| anyhow::anyhow!("{}", e.message()))?
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!(tr("No comparable lines")))?;
    Ok(file.with_language(language.to_owned()))
}

fn merge(name: &str, base: &str, draft: &str, disk: &str) -> Result<(DiffFile, Proposal)> {
    // Don't mistake literal markers already in the file for our own conflicts.
    for input in [base, draft, disk] {
        ensure!(
            !input
                .lines()
                .any(|line| ["<<<<<<<", "|||||||", "=======", ">>>>>>>"]
                    .iter()
                    .any(
                        |m| line == *m || line.strip_prefix(m).is_some_and(|s| s.starts_with(' '))
                    )),
            tr("Existing conflict markers · Merge manually")
        );
    }
    #[cfg(unix)]
    let dir = {
        use std::os::unix::fs::PermissionsExt;
        tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()?
    };
    #[cfg(not(unix))]
    let dir = tempfile::tempdir()?;
    for (label, text) in [("draft", draft), ("base", base), ("disk", disk)] {
        fs::write(dir.path().join(label), text)?;
    }
    let output = projects::git(dir.path())
        .args([
            "merge-file",
            "--stdout",
            "--diff3",
            "-L",
            tr("My draft"),
            "-L",
            tr("Last saved"),
            "-L",
            tr("On disk"),
            "draft",
            "base",
            "disk",
        ])
        .output()?;
    let code = output.status.code().unwrap_or(-1);
    ensure!(
        (0..=127).contains(&code),
        tr("Git could not merge these versions")
    );
    let text = String::from_utf8(output.stdout)?;
    if code == 0 {
        return Ok((compare(name, disk, &text)?, Proposal::Clean(text)));
    }
    let file = DiffFile::parse_conflicts(name.to_owned(), &text)
        .map_err(|e| anyhow::anyhow!("{}", e.message()))?;
    ensure!(
        file.conflicts().len().min(127) == code as usize,
        tr("Unexpected conflict markers")
    );
    Ok((file, Proposal::Conflicts))
}

pub fn review(name: &str, original: &str, draft: &str, disk: String) -> Result<Comparison> {
    let base = original.replace("\r\n", "\n");
    let current = disk.replace("\r\n", "\n");
    let external = compare(name, &base, &current)?;
    let (merged, proposal) = match merge(name, &base, draft, &current) {
        Ok((diff, proposal)) => (Some(diff), proposal),
        Err(e) => (None, Proposal::Unavailable(e.to_string())),
    };
    Ok(Comparison {
        disk,
        external,
        merged,
        proposal,
    })
}

#[cfg(test)]
mod tests {
    use super::{Proposal, review};
    use crate::explorer::{Preflight, preflight};
    use std::fs;

    #[test]
    fn disjoint_edits_are_previewed_without_touching_disk() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("demo.ts");
        let disk = "one\r\nmiddle\r\nexternal\r\n";
        fs::write(&file, disk).unwrap();
        let Preflight::Changed(change) = preflight(
            temp.path(),
            &file,
            "one\r\nmiddle\r\nthree\r\n",
            "mine\nmiddle\nthree\n",
        )
        .unwrap() else {
            panic!("blind save")
        };
        assert_eq!(change.external.additions(), 1);
        assert_eq!(change.external.deletions(), 1);
        let Proposal::Clean(merged) = change.proposal else {
            panic!("expected a clean merge")
        };
        assert_eq!(merged, "mine\nmiddle\nexternal\n");
        assert_eq!(fs::read_to_string(&file).unwrap(), disk);
        let Preflight::Ready(prepared) = preflight(temp.path(), &file, disk, &merged).unwrap()
        else {
            panic!("disk unchanged")
        };
        fs::write(&file, "changed again").unwrap();
        assert!(prepared.commit(temp.path(), &file, disk).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "changed again");
        assert!(matches!(
            preflight(temp.path(), &file, disk, &merged).unwrap(),
            Preflight::Changed(_)
        ));
    }

    #[test]
    fn overlapping_edits_expose_all_three_versions() {
        let change = review("demo.txt", "base\n", "mine\n", "theirs\n".into()).unwrap();
        assert!(matches!(change.proposal, Proposal::Conflicts));
        let merged = change.merged.unwrap();
        assert_eq!(merged.conflicts().len(), 1);
        let conflict = &merged.conflicts()[0];
        assert_eq!(conflict.current_label().as_ref() as &str, "My draft");
        assert_eq!(conflict.incoming_label().as_ref() as &str, "On disk");
        assert!(conflict.base_lines().is_some());
    }

    #[test]
    fn literal_markers_do_not_become_merge_controls() {
        let change = review("demo.txt", "base", "<<<<<<< literal", "new".into()).unwrap();
        assert!(matches!(change.proposal, Proposal::Unavailable(_)));
        assert_eq!(change.external.additions(), 1);
    }
}
