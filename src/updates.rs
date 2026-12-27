use super::{Launcher, i18n, tr};
use gpui::{Window, div, prelude::*, px};
use gpui_component::{
    WindowExt,
    button::{Button, ButtonVariants},
};
use semver::Version;
use std::process::Command;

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

// GitHub redirects /latest to the stable release tag, or to the release list
// before first publication. Inspect just the redirect, without following it.
fn check() -> Update {
    #[cfg(windows)]
    let mut curl = {
        use std::os::windows::process::CommandExt;
        let Some(root) = std::env::var_os("SystemRoot") else {
            return Update::MissingCurl;
        };
        let mut cmd = Command::new(std::path::PathBuf::from(root).join("System32/curl.exe"));
        cmd.creation_flags(0x08000000);
        cmd
    };
    #[cfg(not(windows))]
    let mut curl = Command::new("curl");
    let result = curl
        .args([
            "-q",
            "--fail",
            "--silent",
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

impl Launcher {
    pub(super) fn check_updates(window: &mut Window, cx: &mut gpui::Context<Self>) {
        let state = cx.new(|_| Update::Checking);
        let pending = state.downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let update = state.read(cx);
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
            let mut buttons = div().flex().gap_2().justify_end().child(
                Button::new("close-update")
                    .label(tr("Close"))
                    .on_click(|_, win, cx| win.close_dialog(cx)),
            );
            if let Update::Available(tag) = update {
                let url = format!("{RELEASES}/tag/{tag}");
                buttons = buttons.child(
                    Button::new("open-release")
                        .primary()
                        .label(tr("Open release page"))
                        .on_click(move |_, win, cx| {
                            cx.open_url(&url);
                            win.close_dialog(cx);
                        }),
                );
            }
            dialog
                .centered()
                .w(px(460.))
                .title(tr("Software updates"))
                .child(div().child(message))
                .child(
                    div()
                        .text_sm()
                        .child(i18n::interpolate("Installed version: {}", &[&INSTALLED])),
                )
                .footer(buttons)
        });
        cx.spawn_in(window, async move |_, cx| {
            let result = cx.background_spawn(async { check() }).await;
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
