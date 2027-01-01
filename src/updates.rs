use super::{Launcher, ui};
use gpui::{App, Entity, Window, prelude::*};
use gpui_component::WindowExt;
use semver::Version;
use std::process::Command;

mod install;
pub(super) mod notes;
pub(super) mod whats_new;
use install::{Download, Target};

fn release_build() -> bool {
    !cfg!(debug_assertions) && option_env!("MULTI_LAUNCHER_RELEASE") == Some("1")
}

pub(super) const RELEASES: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases");
pub(super) const INSTALLED: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, PartialEq)]
pub(super) enum Update {
    Checking,
    Unpublished,
    Current,
    Available(String),
    Failed,
    MissingCurl,
}

fn interpret(location: &str, installed: &str) -> Update {
    if location == RELEASES {
        return Update::Unpublished;
    }
    let Some(tag) = location
        .strip_prefix(RELEASES)
        .and_then(|path| path.strip_prefix("/tag/"))
    else {
        return Update::Failed;
    };
    let Ok(latest) = Version::parse(tag.strip_prefix('v').unwrap_or(tag)) else {
        return Update::Failed;
    };
    let current = Version::parse(installed).expect("Cargo package version");
    if latest.cmp_precedence(&current).is_gt() {
        Update::Available(tag.to_owned())
    } else {
        Update::Current
    }
}

fn curl() -> std::io::Result<Command> {
    #[cfg(windows)]
    let mut curl = install::platform::system("curl.exe")?;
    #[cfg(not(windows))]
    let mut curl = Command::new("curl");
    curl.args([
        "-q",
        "--fail",
        "--silent",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        "12",
    ]);
    Ok(curl)
}

// GitHub redirects /latest to the stable release tag, or to the release list
// before first publication. Inspect just the redirect, without following it.
fn check() -> Update {
    let Ok(mut curl) = curl() else {
        return Update::MissingCurl;
    };
    let result = curl
        .args([
            "--head",
            "--max-time",
            "12",
            "--output",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
            "--write-out",
            "%{redirect_url}",
            &format!("{RELEASES}/latest"),
        ])
        .output();
    match result {
        Ok(out) if out.status.success() => {
            interpret(String::from_utf8_lossy(&out.stdout).trim(), INSTALLED)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Update::MissingCurl,
        _ => Update::Failed,
    }
}

pub(super) enum Stage {
    Manual,
    Offer(Target),
    Downloading(u64),
    Ready(Download),
    Installing,
    Failed,
}

pub(super) struct UpdateDialog {
    pub update: Update,
    pub stage: Stage,
    pub release: Option<notes::Release>,
}

impl Launcher {
    pub(super) fn ready_to_restart(&self, cx: &App) -> bool {
        !self.has_open_work()
            && self.launching.is_empty()
            && !self.quitting
            && !self.repositories.values().any(|repo| {
                repo.busy.is_some()
                    || repo
                        .draft
                        .as_ref()
                        .is_some_and(|draft| !draft.read(cx).value().is_empty())
            })
    }

    pub(super) fn advance_update(
        &mut self,
        state: &Entity<UpdateDialog>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let dialog = state.read(cx);
        let Update::Available(tag) = &dialog.update else {
            return;
        };
        let tag = tag.clone();
        let next = match dialog.stage {
            Stage::Offer(_) if self.ready_to_restart(cx) => Stage::Downloading(0),
            Stage::Ready(_) if self.ready_to_restart(cx) => Stage::Installing,
            _ => return,
        };
        let previous = state.update(cx, |dialog, _| std::mem::replace(&mut dialog.stage, next));
        window.refresh();
        let weak = state.downgrade();
        match previous {
            Stage::Offer(target) => {
                cx.spawn_in(window, async move |app, cx| {
                    let release = tag.clone();
                    let (tx, rx) = async_channel::bounded(1);
                    // A long download must not tie up the GPUI worker pool.
                    let (done, result) = async_channel::bounded(1);
                    std::thread::spawn(move || {
                        let _ = done.send_blocking(Download::fetch(&release, target, tx));
                    });
                    while let Ok(bytes) = rx.recv().await {
                        if weak
                            .update_in(cx, |dialog, window, _| {
                                if let Stage::Downloading(previous) = &mut dialog.stage
                                    && *previous != bytes
                                {
                                    *previous = bytes;
                                    window.refresh();
                                }
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                    let result = result
                        .recv()
                        .await
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("download worker stopped")));
                    let _ = weak.update_in(cx, |dialog, window, cx| {
                        dialog.stage = match result {
                            Ok(download) => Stage::Ready(download),
                            Err(error) => {
                                let _ = app.update(cx, |app, _| {
                                    app.record(format!("Update {tag}: {error}"))
                                });
                                Stage::Failed
                            }
                        };
                        window.refresh();
                    });
                })
                .detach();
            }
            Stage::Ready(download) => {
                self.installing_update = true;
                cx.spawn_in(window, async move |app, cx| {
                    let result = cx.background_spawn(async move { download.install() }).await;
                    let _ = app.update_in(cx, |app, window, cx| {
                        if let Err(error) = result {
                            app.installing_update = false;
                            app.record(format!("Update {tag}: {error}"));
                            let _ = weak.update(cx, |dialog, _| dialog.stage = Stage::Failed);
                            window.refresh();
                        } else {
                            window.remove_window();
                        }
                    });
                })
                .detach();
            }
            _ => unreachable!(),
        }
    }

    pub(super) fn check_updates(window: &mut Window, cx: &mut gpui::Context<Self>) {
        let owner = cx.entity();
        let state = cx.new(|_| UpdateDialog {
            update: Update::Checking,
            stage: Stage::Manual,
            release: None,
        });
        let pending = state.downgrade();
        window.open_dialog(cx, move |dialog, window, cx| {
            ui::update_dialog::render(dialog, &state, &owner, window, cx)
        });
        cx.spawn_in(window, async move |_, cx| {
            let (update, target) = cx
                .background_spawn(async {
                    let update = check();
                    let target = match &update {
                        Update::Available(tag) => install::target(tag),
                        _ => None,
                    };
                    (update, target)
                })
                .await;
            let metadata = match &update {
                Update::Available(tag) => {
                    Some((tag.clone(), target.as_ref().map(|t| t.asset.clone())))
                }
                _ => None,
            };
            if pending
                .update_in(cx, |state, window, _| {
                    state.update = update;
                    state.stage = target.map_or(Stage::Manual, Stage::Offer);
                    window.refresh();
                })
                .is_err()
            {
                return;
            }
            if let Some((tag, asset)) = metadata {
                let release = cx
                    .background_spawn(async move {
                        notes::fetch(&tag, asset.as_deref()).unwrap_or_default()
                    })
                    .await;
                let _ = pending.update_in(cx, |state, window, _| {
                    state.release = Some(release);
                    window.refresh();
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_redirects_and_version_precedence() {
        let lookup = |tag: &str| interpret(&format!("{RELEASES}/tag/{tag}"), "0.9.0");
        assert_eq!(lookup("v0.10.0"), Update::Available("v0.10.0".into()));
        assert_eq!(lookup("1.0.0"), Update::Available("1.0.0".into()));
        assert_eq!(lookup("0.9.0+build.2"), Update::Current);
        assert_eq!(lookup("v0.9.0-beta.1"), Update::Current);
        assert_eq!(lookup("v0.8.0"), Update::Current);
        assert_eq!(interpret(RELEASES, INSTALLED), Update::Unpublished);
        for bad in ["v0.10.0/extra", "v1.0.0?redirect=bad", "unknown", ""] {
            assert_eq!(lookup(bad), Update::Failed);
        }
        assert_eq!(
            interpret("https://example.com/releases/tag/v2.0.0", INSTALLED),
            Update::Failed
        );
    }

    #[test]
    #[ignore = "requires curl and a network connection"]
    fn public_release_endpoint() {
        assert!(matches!(
            check(),
            Update::Unpublished | Update::Current | Update::Available(_)
        ));
    }
}
