use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Step {
    Welcome,
    Folders,
    Git,
}

fn callout(title: &'static str, detail: &'static str) -> Div {
    row()
        .items_start()
        .gap_3()
        .p_4()
        .rounded_lg()
        .bg(rgb(0x28241f))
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
                "Welcome to Multi-Launcher",
                "Run scripts, open terminals and review changes across your local projects in one window.",
            ),
            Folders => (
                2,
                "Add project folders",
                "Choose one or more folders. We’ll look inside for Git repositories and packages. You can change these later in the File menu.",
            ),
            Git => (
                3,
                "Before you use Git",
                "Git tools are still in development. Staging, committing and pushing affect your actual repositories.",
            ),
        };
        let next = match step {
            Welcome => "Get started",
            Folders if self.workspace.roots.is_empty() => "Skip for now",
            Folders => "Continue",
            Git => "Open workspace",
        };
        let content = col()
            .gap_4()
            .child(row().gap_3()
                .child(img("launcher.svg").size(px(42.)))
                .child(div().font_weight(FontWeight::SEMIBOLD).child("Multi-Launcher"))
                .child(div().flex_1())
                .child(muted(format!("{index} / 3")))
                .children((1..=3).map(|i| div().rounded_full().w(px(25.)).h(px(4.)).bg(rgb(if i <= index { RUN } else { EDGE })))))
            .child(col().gap_2()
                .child(div().text_size(px(25.)).font_weight(FontWeight::SEMIBOLD).child(title))
                .child(div().text_color(rgb(0xb7c1d3)).child(description)))
            .child(match step {
                Welcome => callout("Early beta", "Multi-Launcher is still in development. Expect occasional bugs and only run scripts from projects you trust."),
                Folders => col()
                    .child(row().child(Button::new("pick-folders").icon(IconName::Plus).label("Add folders")
                        .on_click(cx.listener(|app, _, _, cx| app.add_folder(cx)))))
                    .child(self.folder_list(&cx.entity(), 124.)),
                Git => callout("No Git conflict resolution yet", "If Git reports a conflict, resolve it in your editor or terminal before continuing here."),
            })
            .when(!self.notice.is_empty(), |el| el.child(div().text_color(rgb(RED)).child(self.notice.clone())))
            .child(row().pt_4().border_t_1().border_color(rgb(EDGE))
                .when(step != Welcome, |el| el.child(Button::new("previous").ghost().label("Back")
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.setup = Some(if step == Git { Folders } else { Welcome });
                        cx.notify();
                    }))))
                .child(div().flex_1())
                .child(Button::new("next").primary().label(next)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.setup = match step {
                            Welcome => Some(Folders),
                            Folders => Some(Git),
                            Git => {
                                app.workspace.setup_pending = false;
                                app.scan(cx);
                                app.save();
                                None
                            }
                        };
                        cx.notify();
                    }))));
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
