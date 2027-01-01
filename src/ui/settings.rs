mod environment;
mod keyboard;
use super::*;
use gpui_component::{
    ActiveTheme,
    dialog::DialogFooter,
    input::NumberInput,
    setting::{SettingField, SettingGroup, SettingItem, SettingPage, Settings, SettingsState},
};
use gpui_kit_assets::IconName as KitIcon;

fn toggle(value: &Entity<bool>) -> SettingField<bool> {
    let read = value.clone();
    let write = value.clone();
    SettingField::switch(
        move |cx| *read.read(cx),
        move |checked, cx| {
            write.update(cx, |value, cx| {
                *value = checked;
                cx.notify();
            })
        },
    )
}

fn font_size(size: &Entity<InputState>, cx: &App) -> Option<u8> {
    size.read(cx)
        .value()
        .parse()
        .ok()
        .filter(|v| (9..=32).contains(v))
}

fn page(title: &'static str, icon: KitIcon, group: SettingGroup) -> SettingPage {
    SettingPage::new(title)
        .icon(icon)
        .header_style(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .border_color(rgb(EDGE))
                .style(),
        )
        .group(group)
}

fn appearance_page(
    language: Entity<SharedString>,
    theme: Entity<SharedString>,
    start_all: &Entity<bool>,
    exit_codes: &Entity<bool>,
    size: Entity<InputState>,
) -> SettingPage {
    let selected = language.clone();
    let languages = SettingField::scrollable_dropdown(
        i18n::LANGUAGES
            .iter()
            .map(|&(code, name)| (code.into(), name.into()))
            .collect(),
        move |cx| selected.read(cx).clone(),
        move |code, cx| {
            language.update(cx, |value, cx| {
                *value = code;
                cx.notify();
            })
        },
    )
    .w(px(144.));
    let selected = theme.clone();
    let themes = SettingField::dropdown(
        vec![
            ("system".into(), tr("System").into()),
            ("light".into(), tr("Light").into()),
            ("dark".into(), tr("Dark").into()),
        ],
        move |cx| selected.read(cx).clone(),
        move |mode, cx| {
            theme.update(cx, |value, cx| {
                *value = mode;
                cx.notify();
            })
        },
    )
    .w(px(144.));
    let input = size.clone();
    let title = tr("Terminal font size (9–32 px)");
    let number = SettingField::render(move |_, _, _| {
        NumberInput::new(&input)
            .accessibility_label(title)
            .w(px(144.))
    });
    page(
        tr("Appearance"),
        KitIcon::Palette,
        SettingGroup::new()
            .item(SettingItem::new(tr("Language"), languages))
            .item(SettingItem::new(tr("Theme"), themes))
            .item(SettingItem::new(
                tr("Show All projects on startup"),
                toggle(start_all),
            ))
            .item(SettingItem::new(
                tr("Show terminal exit codes"),
                toggle(exit_codes),
            ))
            .item(SettingItem::new(title, number).id("font-size"))
            .item(SettingItem::render(move |_, _, cx| {
                let size = font_size(&size, cx);
                row()
                    .h(px(58.))
                    .px_3()
                    .bg(rgb(INK))
                    .border_1()
                    .border_color(rgb(EDGE))
                    .rounded_md()
                    .when_some(size, |this, size| {
                        this.font_family(cx.theme().mono_font_family.clone())
                            .text_size(px(size as f32))
                            .child(text("❯").text_color(rgb(RUN)))
                            .child("npm run dev")
                    })
                    .when(size.is_none(), |this| {
                        this.child(muted(tr("Enter a size from 9 to 32.")).text_color(rgb(DIRTY)))
                    })
            })),
    )
}

fn editor_page(
    autosave: &Entity<bool>,
    delay: Entity<InputState>,
    editor: Entity<InputState>,
) -> SettingPage {
    let delay_title = tr("Autosave delay (100–60000 ms)");
    let number = SettingField::render(move |_, _, _| {
        NumberInput::new(&delay)
            .accessibility_label(delay_title)
            .w(px(144.))
    });
    let title = tr("External editor");
    let path = SettingField::render(move |_, _, _| Input::new(&editor).aria_label(title));
    page(
        tr("Editor"),
        KitIcon::FileCode,
        SettingGroup::new()
            .item(SettingItem::new(tr("Autosave"), toggle(autosave)))
            .item(SettingItem::new(delay_title, number).id("autosave-delay"))
            .item(
                SettingItem::new(title, path)
                    .description(tr("Editor executable or full path"))
                    .layout(Axis::Vertical),
            ),
    )
}

impl Launcher {
    pub fn settings(&self, show_shortcuts: bool, window: &mut Window, cx: &mut Context<Self>) {
        let state = cx.new(|cx| SettingsState::new(window, cx));
        if show_shortcuts {
            state.update(cx, |state, cx| {
                state.set_selected_index(
                    gpui_component::setting::SelectIndex {
                        page_ix: 2,
                        group_ix: None,
                    },
                    cx,
                )
            });
        }
        let environment = cx.new(|_| environment::Draft::new(self.workspace.package_resolution));
        let shortcuts = cx.new(|cx| shortcuts::Bindings::new(&self.workspace.shortcuts, cx));
        let language = cx.new(|_| {
            SharedString::from(i18n::LANGUAGES[i18n::language(&self.workspace.language)].0)
        });
        let start_all = cx.new(|_| self.workspace.start_all);
        let theme =
            cx.new(|_| SharedString::from(self.workspace.theme.map_or("system", |m| m.name())));
        let exit_codes = cx.new(|_| !self.workspace.hide_exit_codes);
        let autosave = cx.new(|_| !self.workspace.disable_autosave);
        let delay = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(self.workspace.autosave_delay_ms().to_string())
                .min(*Workspace::AUTOSAVE_RANGE.start() as f64)
                .max(*Workspace::AUTOSAVE_RANGE.end() as f64)
                .step(100.)
        });
        let editor = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("code")
                .default_value(self.workspace.editor.clone())
        });
        let size = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(self.workspace.font_size.unwrap_or(14).to_string())
                .min(9.)
                .max(32.)
                .step(1.)
        });
        let owner = cx.weak_entity();
        let navigation = state.clone();
        let launcher = owner.clone();
        let save = {
            let environment = environment.clone();
            let exit_codes = exit_codes.clone();
            let shortcuts = shortcuts.clone();
            let (language, theme, start_all, size, autosave, delay, editor) = (
                language.clone(),
                theme.clone(),
                start_all.clone(),
                size.clone(),
                autosave.clone(),
                delay.clone(),
                editor.clone(),
            );
            move |_: &ClickEvent, win: &mut Window, cx: &mut App| {
                let Some(font) = font_size(&size, cx) else {
                    navigation.update(cx, |state, cx| state.reveal_item("font-size", cx));
                    return false;
                };
                let Some(ms) = delay
                    .read(cx)
                    .value()
                    .parse()
                    .ok()
                    .filter(|ms| Workspace::AUTOSAVE_RANGE.contains(ms))
                else {
                    navigation.update(cx, |state, cx| state.reveal_item("autosave-delay", cx));
                    delay.read(cx).focus_handle(cx).focus(win, cx);
                    return false;
                };
                let _ = owner.update(cx, |app, cx| {
                    let overrides = shortcuts.read(cx).overrides(cx.platform_info().os);
                    if app.workspace.shortcuts != overrides {
                        app.workspace.shortcuts = overrides;
                        shortcuts::Bindings::new(&app.workspace.shortcuts, cx).install(cx);
                        app.menus.invalidate();
                    }
                    app.workspace.package_resolution = environment.read(cx).mode;
                    app.workspace.editor = editor.read(cx).value().trim().to_owned();
                    app.workspace.hide_exit_codes = !*exit_codes.read(cx);
                    app.workspace.start_all = *start_all.read(cx);
                    app.set_autosave(*autosave.read(cx), ms, cx);
                    app.workspace.font_size = Some(font);
                    app.workspace.theme = match theme.read(cx).as_ref() {
                        "light" => Some(ThemeMode::Light),
                        "dark" => Some(ThemeMode::Dark),
                        _ => None,
                    };
                    set_theme(app.workspace.theme, win, cx);
                    app.set_language(&language.read(cx).clone(), win, cx);
                    set_font(font, cx);
                    app.save();
                });
                true
            }
        };
        window.open_dialog(cx, move |dialog, _, cx| {
            let settings = Settings::new("launcher-settings")
                .state(&state)
                .searchable(true)
                .sidebar_width(px(176.))
                .sidebar_size_range(px(156.)..px(208.))
                .sidebar_style(div().bg(rgb(INK)).style())
                .page(appearance_page(
                    language.clone(),
                    theme.clone(),
                    &start_all,
                    &exit_codes,
                    size.clone(),
                ))
                .page(editor_page(&autosave, delay.clone(), editor.clone()))
                .page(keyboard::keyboard_page(&shortcuts, cx))
                .page(environment::environment_page(
                    launcher.clone(),
                    &environment,
                ));
            let apply = save.clone();
            let confirm = save.clone();
            dialog
                .centered()
                .w(px(752.))
                .bg(rgb(PANEL))
                .border_color(rgb(EDGE))
                .text_color(rgb(WHITE))
                .rounded_xl()
                .title(tr("Settings"))
                .on_ok(save.clone())
                .child(
                    div()
                        .mt_2()
                        .h(px(340.))
                        .rounded_lg()
                        .overflow_hidden()
                        .border_1()
                        .border_color(rgb(EDGE))
                        .child(settings),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("cancel")
                                .ghost()
                                .label(tr("Cancel"))
                                .tooltip_with_action(
                                    tr("Cancel"),
                                    &gpui_component::dialog::Cancel,
                                    Some("Dialog"),
                                )
                                .on_click(|_, win, cx| win.close_dialog(cx)),
                        )
                        .child(Button::new("apply").label(tr("Apply")).on_click(
                            move |event, win, cx| {
                                apply(event, win, cx);
                            },
                        ))
                        .child(
                            Button::new("save")
                                .primary()
                                .min_w_20()
                                .label(tr("Save"))
                                .tooltip_with_action(
                                    tr("Save"),
                                    &gpui_component::dialog::Confirm { secondary: false },
                                    Some("Dialog"),
                                )
                                .on_click(move |event, win, cx| {
                                    if confirm(event, win, cx) {
                                        win.close_dialog(cx);
                                    }
                                }),
                        ),
                )
        });
    }
}
