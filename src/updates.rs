use super::{Launcher, i18n, tr};
use gpui::{App, Entity, Window, div, prelude::*, px};
use gpui_component::{
    WindowExt,
    button::{Button, ButtonVariants},
};
use semver::Version;
use std::process::Command;

mod install;
use install::{Download, Target};

const RELEASES: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases");
const INSTALLED: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, PartialEq)]
enum Update {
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

enum Stage {
    Manual,
    Offer(Target),
    Downloading,
    Ready(Download),
    Installing,
    Failed,
}

struct Dialog {
    update: Update,
    stage: Stage,
}

impl Launcher {
    fn ready_to_restart(&self, cx: &App) -> bool {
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

    fn advance_update(
        &mut self,
        state: &Entity<Dialog>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let dialog = state.read(cx);
        let Update::Available(tag) = &dialog.update else {
            return;
        };
        let tag = tag.clone();
        let next = match dialog.stage {
            Stage::Offer(_) => Stage::Downloading,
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
                    let result = cx
                        .background_spawn(async move { Download::fetch(&release, target) })
                        .await;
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
        let state = cx.new(|_| Dialog {
            update: Update::Checking,
            stage: Stage::Manual,
        });
        let pending = state.downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let Dialog { update, stage } = state.read(cx);
            let message = match update {
                Update::Checking => tr("Checking GitHub for updates…").to_owned(),
                Update::Unpublished => tr("No releases have been published yet.").to_owned(),
                Update::Current => tr("Multi-Launcher is up to date.").to_owned(),
                Update::Available(tag) => {
                    i18n::interpolate("Multi-Launcher {} is available.", &[tag])
                }
                Update::Failed => {
                    tr("Could not check GitHub. Check your connection and try again.").to_owned()
                }
                Update::MissingCurl => tr("Install curl to check for updates.").to_owned(),
            };
            let installing = matches!(stage, Stage::Installing);
            let mut buttons = div().flex().flex_wrap().gap_2().justify_end();
            if !installing {
                buttons = buttons.child(
                    Button::new("close-update")
                        .label(tr("Close"))
                        .on_click(|_, win, cx| win.close_dialog(cx)),
                );
            }
            if let Update::Available(tag) = update
                && !installing
            {
                let url = format!("{RELEASES}/tag/{tag}");
                let manual = matches!(stage, Stage::Manual | Stage::Failed);
                buttons = buttons.child(
                    Button::new("open-release")
                        .when(manual, |button| button.primary())
                        .label(tr("Open release page"))
                        .on_click(move |_, win, cx| {
                            cx.open_url(&url);
                            win.close_dialog(cx);
                        }),
                );
            }
            let action = match stage {
                Stage::Offer(_) => Some(tr("Download update")),
                Stage::Ready(_) => Some(tr("Install and restart")),
                _ => None,
            };
            let blocked = action.is_some() && !owner.read(cx).ready_to_restart(cx);
            let note = match stage {
                _ if blocked => Some(tr(
                    "Finish Git work, save edits, stop scripts and close terminals before updating.",
                )),
                Stage::Downloading => Some(tr("Downloading update…")),
                Stage::Ready(_) => Some(tr(
                    "Download complete. The app will restart after installation.",
                )),
                Stage::Installing => Some(tr("Verifying and installing update…")),
                Stage::Failed => Some(tr("Update failed. Check Help → Show Logs or open the release page.")),
                _ => None,
            };
            if let Some(label) = action.filter(|_| !blocked) {
                let owner = owner.clone();
                let state = state.clone();
                buttons = buttons.child(
                    Button::new("apply-update")
                        .primary()
                        .label(label)
                        .on_click(move |_, win, cx| {
                            owner.update(cx, |app, cx| app.advance_update(&state, win, cx))
                        }),
                );
            }
            dialog
                .centered()
                .w(px(580.))
                .keyboard(!installing)
                .overlay_closable(!installing)
                .close_button(!installing)
                .title(tr("Software updates"))
                .child(div().child(message))
                .when_some(note, |dialog, note| dialog.child(div().child(note)))
                .child(
                    div()
                        .text_sm()
                        .child(i18n::interpolate("Installed version: {}", &[&INSTALLED])),
                )
                .footer(buttons)
        });
        cx.spawn_in(window, async move |_, cx| {
            let result = cx
                .background_spawn(async {
                    let update = check();
                    let stage = match &update {
                        Update::Available(tag) => {
                            install::target(tag).map_or(Stage::Manual, Stage::Offer)
                        }
                        _ => Stage::Manual,
                    };
                    Dialog { update, stage }
                })
                .await;
            let _ = pending.update_in(cx, |state, window, _| {
                *state = result;
                window.refresh();
            });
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
