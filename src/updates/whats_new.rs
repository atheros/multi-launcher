use super::{INSTALLED, Launcher, notes, release_build, ui};
use crate::Workspace;
use gpui::{App, Entity, Window};
use semver::Version;
use std::{
    fs::{self, File, TryLockError},
    io::{self, Read, Seek, Write},
    path::Path,
};

pub(crate) fn open(window: &mut Window, cx: &mut App) {
    ui::update_dialog::whats_new(notes::installed(None), window, cx);
}

pub(crate) fn schedule(view: &Entity<Launcher>, window: &Window, cx: &mut App) {
    if !release_build() {
        return;
    }
    let view = view.clone();
    // Wait until the window's Root is installed before opening a dialog.
    window.defer(cx, move |window, cx| {
        let workspace = Workspace::file();
        let configured = !view.read(cx).workspace.setup_pending && workspace.is_file();
        let marker = workspace.with_file_name("last_seen_version");
        if let Err(error) = on_launch(&marker, INSTALLED, configured, |since| {
            let release = notes::installed(since);
            if !release.lines.is_empty() {
                ui::update_dialog::whats_new(release, window, cx);
            }
        }) {
            view.update(cx, |app, _| app.record(format!("What’s new: {error}")));
        }
    });
}

fn on_launch(
    path: &Path,
    installed: &str,
    configured: bool,
    show: impl FnOnce(Option<&Version>),
) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let mut file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    // Two instances can start together. Only one should announce the release.
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(()),
        Err(TryLockError::Error(error)) => return Err(error),
    }
    let mut saved = String::new();
    file.read_to_string(&mut saved)?;
    let previous = Version::parse(saved.trim()).ok();
    let current = Version::parse(installed).expect("Cargo package version");
    if previous
        .as_ref()
        .is_some_and(|last| !current.cmp_precedence(last).is_gt())
    {
        return Ok(());
    }

    // New users see setup instead. Record their baseline so the next start
    // doesn't look like an upgrade from a version that predates this marker.
    if configured {
        show(previous.as_ref());
    }
    file.rewind()?;
    file.write_all(installed.as_bytes())?;
    file.set_len(installed.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_establishes_a_baseline_without_showing_notes() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("config/last_seen_version");
        for configured in [false, true] {
            on_launch(&marker, "0.9.0", configured, |_| {
                panic!("unexpected dialog")
            })
            .unwrap();
        }
        assert_eq!(fs::read_to_string(marker).unwrap(), "0.9.0");
    }

    #[test]
    fn existing_workspaces_see_each_upgrade_once_even_after_a_downgrade() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("last_seen_version");
        let mut shown = vec![];
        for version in [
            "0.9.0",
            "0.9.0",
            "0.10.0",
            "0.10.0+build.2",
            "0.8.0",
            "0.10.0",
        ] {
            on_launch(&marker, version, true, |previous| {
                shown.push((version, previous.cloned()));
            })
            .unwrap();
        }
        assert_eq!(
            shown,
            [("0.9.0", None), ("0.10.0", Some(Version::new(0, 9, 0)))]
        );
        assert_eq!(fs::read_to_string(marker).unwrap(), "0.10.0");
    }

    #[test]
    fn overlapping_launches_only_open_one_dialog() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("last_seen_version");
        on_launch(&marker, "1.0.0", true, |_| {
            on_launch(&marker, "1.0.0", true, |_| panic!("duplicate dialog")).unwrap();
        })
        .unwrap();
    }
}
