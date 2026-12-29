use super::*;
use std::sync::{Arc, LazyLock};

static LOGO: LazyLock<Arc<RenderImage>> = LazyLock::new(|| {
    SvgRenderer::new(Arc::new(()))
        .render_single_frame(include_bytes!("../../assets/Multi-Launcher.svg"), 0.1)
        .expect("valid application icon")
});

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Step {
    Welcome,
    Folders,
    Git,
}

#[cfg(test)]
mod tests {
    #[test]
    fn setup_logo_is_visible() {
        assert!(
            super::LOGO
                .as_bytes(0)
                .unwrap()
                .chunks_exact(4)
                .any(|p| p[3] != 0)
        );
    }
}

fn callout(title: &'static str, detail: &'static str) -> Div {
    row()
        .items_start()
        .gap_3()
        .p_4()
        .rounded_lg()
        .bg(rgb(Tone(0x28241f, 0xfff3dd)))
        .child(icon("circle-alert", DIRTY).mt_1().size(px(18.)))
        .child(
            col()
                .flex_1()
                .gap_1()
                .child(
                    div()
                        .text_color(rgb(DIRTY))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(div().child(detail)),
        )
}

impl Launcher {
    pub(super) fn setup_view(&self, step: Step, cx: &mut Context<Self>) -> Div {
        use Step::*;
        let (index, title, description) = match step {
            Welcome => (
                1,
                tr("Welcome to Multi-Launcher"),
                tr(
                    "Run scripts, open terminals and review changes across your local projects in one window.",
                ),
            ),
            Folders => (
                2,
                tr("Add project folders"),
                tr(
                    "Choose one or more folders. We’ll look inside for Git repositories and packages. You can change these later in the File menu.",
                ),
            ),
            Git => (
                3,
                tr("Before you use Git"),
                tr(
                    "Git tools are still in development. Staging, committing and pushing affect your actual repositories.",
                ),
            ),
        };
        let next = match step {
            Welcome => tr("Get started"),
            Folders if self.workspace.roots.is_empty() => tr("Skip for now"),
            Folders => tr("Continue"),
            Git => tr("Open workspace"),
        };
        let owner = cx.weak_entity();
        let header = row()
            .gap_3()
            .child(img(LOGO.clone()).size(px(42.)))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Multi-Launcher"),
            )
            .child(div().flex_1())
            .child(muted(format!("{index} / 3")))
            .children((1..=3).map(|i| {
                div()
                    .rounded_full()
                    .w(px(25.))
                    .h(px(4.))
                    .bg(rgb(if i <= index { RUN } else { EDGE }))
            }));
        let body = match step {
            Welcome => col().gap_4()
                .child(language_picker(&self.workspace.language, move |code, win, cx| {
                    let _ = owner.update(cx, |app, cx| {
                        app.set_language(code, win, cx);
                        app.save();
                    });
                }))
                .child(callout(
                    tr("Early beta"),
                    tr("Multi-Launcher is still in development. Expect occasional bugs and only run scripts from projects you trust."),
                )),
            Folders => col()
                .child(row().child(
                    Button::new("pick-folders")
                        .icon(IconName::Plus)
                        .label(tr("Add folders"))
                        .on_click(cx.listener(|app, _, _, cx| app.add_folder(cx))),
                ))
                .child(self.folder_list(&cx.entity(), 124.))
                .when(self.sessions.values().any(|session| session.live), |el| {
                    el.child(div().mt_2().text_sm().text_color(rgb(DIRTY))
                        .child(tr("Stop running scripts before removing folders.")))
                }),
            Git => callout(
                tr("No Git conflict resolution yet"),
                tr("If Git reports a conflict, resolve it in your editor or terminal before continuing here."),
            ),
        };
        let footer =
            row()
                .pt_4()
                .border_t_1()
                .border_color(rgb(EDGE))
                .when(step != Welcome, |el| {
                    el.child(Button::new("previous").ghost().label(tr("Back")).on_click(
                        cx.listener(move |app, _, _, cx| {
                            app.setup = Some(if step == Git { Folders } else { Welcome });
                            cx.notify();
                        }),
                    ))
                })
                .child(div().flex_1())
                .when(!self.workspace.setup_pending && step != Git, |el| {
                    el.child(
                        Button::new("return")
                            .ghost()
                            .label(tr("Return to workspace"))
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.setup = None;
                                cx.notify();
                            })),
                    )
                })
                .child(
                    Button::new("next")
                        .primary()
                        .label(next)
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.setup = match step {
                                Welcome => Some(Folders),
                                Folders => Some(Git),
                                Git => {
                                    if app.workspace.setup_pending {
                                        app.workspace.setup_pending = false;
                                        app.scan(cx);
                                        app.save();
                                    }
                                    None
                                }
                            };
                            cx.notify();
                        })),
                );
        let content = col()
            .gap_4()
            .child(header)
            .child(
                col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(25.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_color(rgb(Tone(0xb7c1d3, 0x40516a)))
                            .child(description),
                    ),
            )
            .child(body)
            .when(!self.notice.is_empty(), |el| {
                el.child(div().text_color(rgb(RED)).child(self.notice.clone()))
            })
            .child(footer);
        col()
            .size_full()
            .items_center()
            .justify_center()
            .bg(rgb(INK))
            .text_color(rgb(WHITE))
            .text_size(px(15.))
            .child(
                col()
                    .id("setup")
                    .overflow_y_scroll()
                    .w(px(580.))
                    .max_h(relative(0.96))
                    .p_6()
                    .rounded_xl()
                    .border_1()
                    .border_color(rgb(EDGE))
                    .bg(rgb(PANEL))
                    .child(content.flex_shrink_0()),
            )
    }
}
