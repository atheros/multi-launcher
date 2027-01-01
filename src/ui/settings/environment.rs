use super::*;
use crate::environment::Mode;
use gpui_component::Disableable;

pub(super) struct Draft {
    pub mode: Mode,
    busy: bool,
    result: Option<Result<String, String>>,
}

impl Draft {
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            busy: false,
            result: None,
        }
    }
}

fn refresh(owner: &WeakEntity<Launcher>, draft: &Entity<Draft>, cx: &mut App) {
    let Ok((resolver, project)) = owner.update(cx, |app, _| {
        app.resolver = Default::default();
        (app.resolver.clone(), app.selected.clone())
    }) else {
        return;
    };
    let mode = draft.update(cx, |state, cx| {
        state.busy = true;
        state.result = None;
        cx.notify();
        state.mode
    });
    let draft = draft.downgrade();
    cx.spawn(async move |cx| {
        let result = cx
            .background_spawn(async move {
                let Some(project) = project else {
                    return Ok(tr("Environment cache cleared").to_owned());
                };
                let package = package::load(&project)?;
                if package.manager.is_empty() {
                    return Ok(tr("Choose a package with scripts").to_owned());
                }
                let resolved = resolver.resolve(&project, package.manager, mode)?;
                let node = resolved.node_version().unwrap_or_else(|| "—".into());
                Ok::<_, anyhow::Error>(format!(
                    "{}  ·  Node {}\n{}",
                    resolved.source.label(),
                    node,
                    resolved.executable.display()
                ))
            })
            .await;
        let _ = draft.update(cx, |state, cx| {
            state.busy = false;
            if state.mode == mode {
                state.result = Some(result.map_err(|e| format!("{e:#}")));
            }
            cx.notify();
            cx.refresh_windows();
        });
    })
    .detach();
}

pub(super) fn environment_page(owner: WeakEntity<Launcher>, draft: &Entity<Draft>) -> SettingPage {
    let read = draft.clone();
    let write = draft.clone();
    let field = SettingField::dropdown(
        Mode::ALL
            .iter()
            .map(|m| (m.label().into(), m.label().into()))
            .collect(),
        move |cx| read.read(cx).mode.label().into(),
        move |label, cx| {
            if let Some(mode) = Mode::ALL.into_iter().find(|m| m.label() == label.as_ref()) {
                write.update(cx, |state, cx| {
                    state.mode = mode;
                    state.result = None;
                    cx.notify();
                });
            }
        },
    )
    .w(px(160.));
    let state = draft.clone();
    page(
        tr("Environment"),
        KitIcon::SquareTerminal,
        SettingGroup::new()
            .item(SettingItem::new(tr("Package manager resolution"), field))
            .item(SettingItem::render(move |_, _, cx| {
                let draft = state.read(cx);
                let description = match draft.mode {
                    Mode::Automatic => {
                        tr("Try .nvmrc, system PATH, the NVM default, then shell PATH.")
                    }
                    Mode::System => tr("Use only the PATH inherited by Multi-Launcher."),
                    Mode::Shell => tr("Load PATH from your shell once per session."),
                    Mode::Nvm => tr("Use the nearest .nvmrc or the default NVM version."),
                };
                let action = state.clone();
                let launcher = owner.clone();
                let project = owner
                    .upgrade()
                    .and_then(|app| app.read(cx).selected.clone());
                col()
                    .gap_3()
                    .text_size(px(13.))
                    .child(div().text_color(rgb(MUTED)).child(description))
                    .child(
                        row()
                            .child(
                                muted(project.as_deref().map(projects::name).unwrap_or_default())
                                    .flex_1(),
                            )
                            .child(
                                Button::new("refresh-environment")
                                    .label(if draft.busy {
                                        tr("Checking environment…")
                                    } else {
                                        tr("Refresh environment")
                                    })
                                    .disabled(draft.busy)
                                    .on_click(move |_, _, cx| refresh(&launcher, &action, cx)),
                            ),
                    )
                    .when_some(draft.result.as_ref(), |el, result| {
                        let (message, color) = match result {
                            Ok(message) => (message, WHITE),
                            Err(error) => (error, DIRTY),
                        };
                        el.child(
                            div()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(EDGE))
                                .p_3()
                                .bg(rgb(INK))
                                .text_color(rgb(color))
                                .child(message.clone()),
                        )
                    })
            })),
    )
}
