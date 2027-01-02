use super::*;
use crate::{
    package::Task,
    project_config::{RUNNER_FILE, RunnerConfig},
};
use gpui_component::{
    dialog::DialogFooter,
    radio::{Radio, RadioGroup},
    scroll::ScrollableElement,
};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum RunnerAction {
    Run,
    Choose,
}

const ROW_HEIGHT: f32 = 56.;
const ROW_GAP: f32 = 4.;

impl RunnerAction {
    fn target(
        self,
        path: &std::path::Path,
        default: Option<&str>,
        package: &package::Package,
        live: impl FnOnce(&Key) -> bool,
    ) -> Option<Key> {
        if self == Self::Choose {
            return None;
        }
        let key = Key(path.to_owned(), Task::Script(default?.to_owned()));
        // A running script remains reachable even if removed from package.json.
        (live(&key) || package.tasks.iter().any(|(task, _)| task == &key.1)).then_some(key)
    }
}

impl Launcher {
    pub(crate) fn project_runner(
        &mut self,
        path: PathBuf,
        config: RunnerConfig,
        action: RunnerAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Only offer declared scripts. The sidebar also includes install and past failures.
        let package = &self.script_cache[&path];
        let saved = config.default_runner();
        if let Some(key) = action.target(&path, saved, package, |key| {
            self.sessions.get(key).is_some_and(|s| s.live)
        }) {
            self.script_action(key, Command::Run, window, cx);
            return;
        }
        let mut scripts: Vec<_> = package
            .tasks
            .iter()
            .filter_map(|(task, command)| {
                let Task::Script(name) = task else {
                    return None;
                };
                Some((name.clone(), command.clone()))
            })
            .collect();
        if scripts.is_empty() {
            self.notices.push(format!(
                "{} · {}",
                projects::name(&path),
                tr("No package scripts")
            ));
            return;
        }

        let index = scripts
            .iter()
            .position(|(name, _)| Some(name.as_str()) == saved);
        let missing = saved.filter(|_| index.is_none()).map(str::to_owned);
        // Keep the suggested runner visible even in a long list.
        let index = index
            .or_else(|| scripts.iter().position(|(name, _)| name == "dev"))
            .unwrap_or(0);
        scripts[..=index].rotate_right(1);

        let owner = cx.entity();
        let choice = cx.new(|_| 0usize);
        let error = cx.new(|_| String::new());
        let manager = package.manager;
        let scripts = Rc::new(scripts);
        let config = Rc::new(config);
        window.open_dialog(cx, move |dialog, win, cx| {
            let app = owner.read(cx);
            let selected = *choice.read(cx);
            let key = |i: usize| Key(path.clone(), Task::Script(scripts[i].0.clone()));
            let live = |i| app.sessions.get(&key(i)).is_some_and(|s| s.live);
            let select = choice.clone();
            let rows = ((win.viewport_size().height - px(280.)) / px(ROW_HEIGHT + ROW_GAP))
                .floor()
                .clamp(2., 8.);
            let height = px(rows * (ROW_HEIGHT + ROW_GAP) - ROW_GAP);
            let list = RadioGroup::vertical("runner-list")
                .gap(px(ROW_GAP))
                .when(scripts.len() > rows as usize, |list| list.pr_3())
                .selected_index(Some(selected))
                .on_change(move |i, window, cx| {
                    select.update(cx, |value, _| *value = *i);
                    window.refresh();
                })
                .children(scripts.iter().enumerate().map(|(i, (name, command))| {
                    runner_row(i, name, command, selected == i, live(i))
                }));
            let save_label = match action {
                RunnerAction::Choose => tr("Save"),
                RunnerAction::Run if live(selected) => tr("Save & open"),
                RunnerAction::Run => tr("Save & run"),
            };
            let message = error.read(cx).clone();
            let save = {
                let owner = owner.clone();
                let config = config.clone();
                let selected_key = key(selected);
                let scripts = scripts.clone();
                let error = error.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let dir = &selected_key.0;
                    let (name, command) = &scripts[selected];
                    let dirty = owner
                        .read(cx)
                        .explorer
                        .documents
                        .get(&dir.join(RUNNER_FILE))
                        .is_some_and(|doc| doc.dirty);
                    let result = if dirty {
                        Err(anyhow::anyhow!(tr("Save the open draft first.")))
                    } else {
                        config.save(dir, manager, name, command)
                    };
                    if let Err(err) = result {
                        error.update(cx, |msg, _| *msg = format!("{} · {err}", tr("Save failed")));
                        window.refresh();
                        return false;
                    }
                    if action == RunnerAction::Run {
                        let key = selected_key.clone();
                        let owner = owner.clone();
                        window.defer(cx, move |window, cx| {
                            owner.update(cx, |app, cx| {
                                if app.selected.as_ref() == Some(&key.0) {
                                    app.script_action(key, Command::Run, window, cx);
                                }
                            });
                        });
                    }
                    true
                }
            };
            dialog
                .centered()
                .w(px(496.))
                .rounded_xl()
                .bg(rgb(PANEL))
                .border_color(rgb(EDGE))
                .text_color(rgb(WHITE))
                .text_size(px(14.))
                .title(runner_heading(&path, manager))
                .on_ok(save.clone())
                .child(
                    col()
                        .gap_3()
                        .mt_1()
                        .child(div().text_size(px(13.)).text_color(rgb(MUTED)).child(tr(
                            "Choose a script to run when you double-click this project.",
                        )))
                        .when_some(missing.clone(), |el, name| {
                            el.child(
                                row().child(icon("circle-alert", DIRTY)).child(
                                    text(format!("{} · {name}", tr("Script missing")))
                                        .text_color(rgb(DIRTY)),
                                ),
                            )
                        })
                        .child(div().max_h(height).overflow_y_scrollbar().child(list))
                        .when(!message.is_empty(), |el| {
                            el.child(div().text_size(px(12.)).text_color(rgb(RED)).child(message))
                        }),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            row()
                                .flex_1()
                                .child(icon("file-code", MUTED))
                                .child(muted(RUNNER_FILE)),
                        )
                        .child(
                            Button::new("cancel")
                                .ghost()
                                .label(tr("Cancel"))
                                .on_click(|_, win, cx| win.close_dialog(cx)),
                        )
                        .child(
                            Button::new("save-runner")
                                .primary()
                                .label(save_label)
                                .on_click(move |event, win, cx| {
                                    if save(event, win, cx) {
                                        win.close_dialog(cx);
                                    }
                                }),
                        ),
                )
        });
    }
}

fn runner_heading(path: &std::path::Path, manager: &str) -> Div {
    row()
        .gap_3()
        .pr_6()
        .child(
            row()
                .justify_center()
                .size(px(42.))
                .flex_shrink_0()
                .rounded_lg()
                .bg(rgb(SELECT))
                .child(icon("square-terminal", BLUE).size(px(23.))),
        )
        .child(
            col()
                .flex_1()
                .gap_1()
                .child(
                    text(tr("Default runner"))
                        .text_size(px(18.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    muted(format!("{}  ·  {}", projects::name(path), manager))
                        .font_weight(FontWeight::NORMAL),
                ),
        )
}

fn runner_row(i: usize, name: &str, command: &str, selected: bool, live: bool) -> Radio {
    Radio::new(("runner", i))
        .accessibility_label(name.to_owned())
        .tooltip(command.to_owned())
        .w_full()
        .h(px(ROW_HEIGHT))
        .flex_shrink_0()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .rounded_lg()
        .border_1()
        .border_color(rgb(if selected { BLUE } else { EDGE }))
        .bg(rgb(if selected { SELECT } else { INK }))
        .when(!selected, |el| el.hover(|s| s.bg(rgb(HOVER))))
        .child(
            row()
                .min_w_0()
                .child(
                    text(name.to_owned())
                        .flex_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(if selected { BLUE } else { WHITE })),
                )
                .when(live, |el| {
                    el.child(
                        row()
                            .gap_1()
                            .child(dot(RUN))
                            .child(label(tr("Running")).text_color(rgb(RUN))),
                    )
                }),
        )
        .child(muted(command.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::{Key, PathBuf, RunnerAction, Task, package};

    #[test]
    fn double_click_only_targets_the_configured_script_or_its_live_session() {
        let dir = PathBuf::from("web");
        let dev = Task::Script("dev".into());
        let package = package::Package {
            manager: "npm",
            tasks: vec![
                (dev.clone(), "vite".into()),
                (Task::Install, "npm install".into()),
            ],
        };
        let run = |name| RunnerAction::Run.target(&dir, name, &package, |_| false);
        assert_eq!(run(None), None);
        assert_eq!(run(Some("install")), None);
        assert_eq!(run(Some("old")), None);
        assert_eq!(run(Some("dev")), Some(Key(dir.clone(), dev)));
        let live = Key(dir.clone(), Task::Script("old".into()));
        assert_eq!(
            RunnerAction::Run.target(&dir, Some("old"), &package, |k| k == &live),
            Some(live)
        );
        assert_eq!(
            RunnerAction::Choose.target(&dir, Some("dev"), &package, |_| true),
            None
        );
    }
}
