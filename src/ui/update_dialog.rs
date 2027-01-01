use super::*;
use crate::updates::{
    INSTALLED, RELEASES, Stage, Update, UpdateDialog,
    notes::{Line, Release},
};
use gpui_component::{
    Disableable,
    alert::Alert,
    dialog::{Dialog, DialogFooter},
    live_region::LiveRegion,
    progress::Progress,
    scroll::ScrollableElement,
    spinner::Spinner,
    tag::Tag,
};
use gpui_kit_assets::IconName as KitIcon;

fn version_tag(tag: &str) -> Tag {
    Tag::custom(rgb(SELECT).into(), rgb(BLUE).into(), rgb(SELECT).into())
        .small()
        .child(tag.to_owned())
}

fn summary(update: &Update, stage: &Stage) -> Div {
    let title = match update {
        Update::Checking => tr("Checking GitHub for updates…"),
        Update::Unpublished => tr("No releases have been published yet."),
        Update::Current => tr("Multi-Launcher is up to date."),
        Update::Failed | Update::MissingCurl => tr("Couldn’t check for updates"),
        Update::Available(_) => match stage {
            Stage::Downloading(_) => tr("Downloading update…"),
            Stage::Ready(_) => tr("Ready to install"),
            Stage::Installing => tr("Verifying and installing update…"),
            Stage::Failed => tr("Update failed"),
            _ => tr("Update available"),
        },
    };
    let mut versions = row()
        .text_color(rgb(MUTED))
        .text_size(px(13.))
        .child(format!("Multi-Launcher  v{INSTALLED}"));
    if let Update::Available(tag) = update {
        versions = versions
            .child(icon("arrow-right", MUTED))
            .child(version_tag(tag));
    }
    let heading = row()
        .text_size(px(19.))
        .font_weight(FontWeight::SEMIBOLD)
        .when(matches!(update, Update::Checking), |el| {
            el.child(Spinner::new().color(rgb(BLUE).into()))
        })
        .when(
            matches!(update, Update::Current) || matches!(stage, Stage::Ready(_)),
            |el| el.child(icon("circle-check", GREEN).size(px(19.))),
        )
        .child(LiveRegion::new("update-status", title).min_w_0().flex_1());
    row()
        .gap_3()
        .child(img(setup::LOGO.clone()).size(px(56.)).flex_shrink_0())
        .child(col().flex_1().gap_1().child(heading).child(versions))
}

fn release_button(tag: &str) -> Button {
    let url = format!("{RELEASES}/tag/{tag}");
    Button::new("open-release")
        .icon(KitIcon::ExternalLink)
        .label(tr("Open release page"))
        .on_click(move |_, _, cx| cx.open_url(&url))
}

fn notes(tag: &str, release: Option<&Release>, stage: &Stage, height: Pixels) -> Div {
    let header = row()
        .justify_between()
        .flex_wrap()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("What’s new")),
        )
        .when(
            !matches!(stage, Stage::Manual | Stage::Failed | Stage::Installing),
            |el| el.child(release_button(tag).ghost().small()),
        );
    col()
        .gap_2()
        .child(header)
        .child(notes_content(release, height))
}

fn notes_content(release: Option<&Release>, height: Pixels) -> Div {
    let content = col()
        .gap_2()
        .px_4()
        .py_3()
        .text_size(px(13.))
        .line_height(px(19.));
    let content = match release {
        None => content.child(
            row()
                .child(Spinner::new().small())
                .child(muted(tr("Loading release notes…"))),
        ),
        Some(release) if release.lines.is_empty() => content.child(
            div()
                .text_color(rgb(MUTED))
                .child(tr("Release notes are unavailable.")),
        ),
        Some(release) => content.children(release.lines.iter().enumerate().map(|(i, line)| {
            match line {
                Line::Version(version) => div()
                    .when(i > 0, |el| {
                        el.mt_2().pt_3().border_t_1().border_color(rgb(EDGE))
                    })
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(version.clone()),
                Line::Heading(title) => div()
                    .when(i > 0, |el| el.mt_2())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(BLUE))
                    .child(title.clone()),
                Line::Bullet(text) => row()
                    .items_start()
                    .child(
                        div()
                            .mt(px(7.))
                            .flex_shrink_0()
                            .rounded_full()
                            .size(px(5.))
                            .bg(rgb(MUTED)),
                    )
                    .child(div().flex_1().min_w_0().child(text.clone())),
                Line::Text(text) => div().child(text.clone()),
            }
            .flex_shrink_0()
        })),
    };
    div()
        .rounded_lg()
        .border_1()
        .border_color(rgb(EDGE))
        .bg(rgb(INK))
        .overflow_hidden()
        .child(content.max_h(height).overflow_y_scrollbar())
}

fn frame(dialog: Dialog) -> Dialog {
    dialog
        .centered()
        .w(px(532.))
        .rounded_xl()
        .bg(rgb(PANEL))
        .border_color(rgb(EDGE))
        .text_color(rgb(WHITE))
        .text_size(px(14.))
}

pub(crate) fn whats_new(release: Release, window: &mut Window, cx: &mut App) {
    let tag = format!("v{INSTALLED}");
    window.open_dialog(cx, move |dialog, window, _| {
        let height = (window.viewport_size().height - px(288.)).clamp(px(116.), px(400.));
        let header = row()
            .justify_between()
            .flex_wrap()
            .child(
                row()
                    .gap_3()
                    .child(img(setup::LOGO.clone()).size(px(48.)).flex_shrink_0())
                    .child(
                        div()
                            .text_size(px(19.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Multi-Launcher"),
                    )
                    .child(version_tag(&tag)),
            )
            .child(release_button(&tag).ghost().small());
        frame(dialog)
            .title(tr("What’s new"))
            .child(
                col()
                    .gap_4()
                    .child(header)
                    .child(notes_content(Some(&release), height)),
            )
            .footer(
                Button::new("close-whats-new")
                    .primary()
                    .label(tr("Close"))
                    .on_click(|_, win, cx| win.close_dialog(cx)),
            )
    });
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.)
}

fn transfer_details(received: u64, size: Option<u64>) -> (String, Option<f32>) {
    let total = size.filter(|&n| n > 0 && n >= received);
    let percent = total.map(|n| 100. * received as f32 / n as f32);
    let mut label = megabytes(received);
    if let Some(total) = total {
        label.push_str(&format!(" / {}", megabytes(total)));
    }
    (label, percent)
}

fn transfer(received: u64, size: Option<u64>) -> Div {
    let (amount, percent) = transfer_details(received, size);
    col()
        .gap_2()
        .child(
            Progress::new("update-progress")
                .color(rgb(BLUE))
                .accessibility_label(tr("Downloading update…"))
                .loading(percent.is_none())
                .value(percent.unwrap_or_default()),
        )
        .child(
            row()
                .justify_between()
                .child(muted(amount))
                .when_some(percent, |el, n| {
                    el.child(label(format!("{}%", n.floor() as u32)))
                }),
        )
}

pub(crate) fn render(
    dialog: Dialog,
    state: &Entity<UpdateDialog>,
    owner: &Entity<Launcher>,
    window: &Window,
    cx: &App,
) -> Dialog {
    let UpdateDialog {
        update,
        stage,
        release,
    } = state.read(cx);
    let installing = matches!(stage, Stage::Installing);
    let actionable = matches!(stage, Stage::Offer(_) | Stage::Ready(_));
    let blocked = actionable && !owner.read(cx).ready_to_restart(cx);
    let mut body = col()
        .flex_shrink_0()
        .gap_4()
        .pt_2()
        .child(summary(update, stage));
    let mut footer = DialogFooter::new().flex_wrap().items_center();
    if let Update::Available(tag) = update {
        let height = (window.viewport_size().height - px(340.)).clamp(px(116.), px(220.));
        body = body.child(notes(tag, release.as_ref(), stage, height));
        let size = release.as_ref().and_then(|r| r.size);
        match stage {
            Stage::Offer(_) => {
                if let Some(size) = size {
                    footer = footer.child(muted(megabytes(size))).child(div().flex_1());
                }
            }
            Stage::Downloading(bytes) => {
                body = body.child(transfer(*bytes, size));
            }
            Stage::Ready(_) | Stage::Installing if !blocked => {
                if installing {
                    body = body.child(
                        Progress::new("install-progress")
                            .color(rgb(BLUE))
                            .loading(true)
                            .accessibility_label(tr("Verifying and installing update…")),
                    );
                }
                body = body.child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(MUTED))
                        .child(tr("Multi-Launcher will restart after installation.")),
                );
            }
            _ => {}
        }
    }
    let error = match update {
        Update::Failed => Some(tr(
            "Could not check GitHub. Check your connection and try again.",
        )),
        Update::MissingCurl => Some(tr("Install curl to check for updates.")),
        _ if matches!(stage, Stage::Failed) => Some(tr(
            "Update failed. Check Help → Show Logs or open the release page.",
        )),
        _ => None,
    };
    if let Some(message) = error {
        body = body.child(Alert::error("update-error", message).small());
    }
    if blocked {
        body = body.child(Alert::warning("update-blocked", tr(
            "Finish Git work, save edits, stop scripts and close terminals before updating."
        )).small());
    }
    if !installing {
        let cancel = matches!(stage, Stage::Downloading(_)) || matches!(update, Update::Checking);
        footer = footer.child(
            Button::new("close-update")
                .when(matches!(update, Update::Available(_)) && !cancel, |b| {
                    b.ghost()
                })
                .label(match stage {
                    Stage::Ready(_) => tr("Discard download"),
                    _ if cancel => tr("Cancel"),
                    _ => tr("Close"),
                })
                .on_click(|_, win, cx| win.close_dialog(cx)),
        );
        if let Update::Available(tag) = update
            && matches!(stage, Stage::Manual | Stage::Failed)
        {
            footer = footer.child(release_button(tag).primary());
        }
        if actionable {
            let state = state.clone();
            let owner = owner.clone();
            let (glyph, title) = if matches!(stage, Stage::Offer(_)) {
                (KitIcon::Download, tr("Download update"))
            } else {
                (KitIcon::RefreshCw, tr("Install and restart"))
            };
            footer = footer.child(
                Button::new("apply-update")
                    .primary()
                    .disabled(blocked)
                    .icon(glyph)
                    .label(title)
                    .on_click(move |_, win, cx| {
                        owner.update(cx, |app, cx| app.advance_update(&state, win, cx))
                    }),
            );
        }
    }
    frame(dialog)
        .keyboard(!installing)
        .overlay_closable(!installing && !matches!(stage, Stage::Downloading(_) | Stage::Ready(_)))
        .close_button(!installing)
        .on_ok(|_, _, _| false)
        .title(tr("Software updates"))
        .child(body)
        .when(!installing, |dialog| dialog.footer(footer))
}

#[cfg(test)]
mod tests {
    use super::transfer_details;

    #[test]
    fn progress_uses_only_a_known_consistent_total() {
        assert_eq!(
            transfer_details(1_500_000, Some(2_000_000)),
            ("1.5 MB / 2.0 MB".into(), Some(75.))
        );
        for size in [None, Some(0), Some(500_000)] {
            assert_eq!(transfer_details(1_500_000, size), ("1.5 MB".into(), None));
        }
    }
}
