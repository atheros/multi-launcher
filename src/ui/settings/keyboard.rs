use super::*;
use crate::shortcuts::{self, Bindings};
use gpui_component::{Disableable, kbd::Kbd};

pub(super) fn keyboard_page(draft: &Entity<Bindings>, cx: &App) -> SettingPage {
    let mut group = SettingGroup::new();
    for (index, entry) in draft.read(cx).entries().iter().enumerate() {
        let title = tr(entry.title);
        let draft = draft.clone();
        let field = SettingField::render(move |_, _, cx| {
            let entry = &draft.read(cx).entries()[index];
            let label = entry
                .key
                .as_ref()
                .map(Kbd::format)
                .unwrap_or_else(|| tr("Unassigned").into());
            let edit = draft.clone();
            let remove = draft.clone();
            let reset = draft.clone();
            row()
                .gap_1()
                .child(
                    Button::new("record")
                        .small()
                        .accessibility_label(format!("{title} · {label}"))
                        .label(label)
                        .min_w(px(112.))
                        .on_click(move |_, win, cx| record(edit.clone(), index, None, win, cx)),
                )
                .child(
                    Button::new("remove")
                        .small()
                        .ghost()
                        .icon(IconName::Close)
                        .tooltip(tr("Remove"))
                        .disabled(entry.key.is_none())
                        .on_click(move |_, win, cx| assign(&remove, index, None, win, cx)),
                )
                .child(
                    Button::new("reset-key")
                        .small()
                        .ghost()
                        .icon(IconName::Undo2)
                        .tooltip(tr("Reset shortcut"))
                        .disabled(entry.key == entry.default)
                        .on_click(move |_, win, cx| {
                            let current = reset.read(cx);
                            let default = current.entries()[index].default.clone();
                            if default
                                .as_ref()
                                .is_some_and(|k| current.conflict(index, k).is_some())
                            {
                                record(reset.clone(), index, default, win, cx);
                            } else {
                                assign(&reset, index, default, win, cx);
                            }
                        }),
                )
        });
        let key = entry.key.as_ref().map(Kbd::format).unwrap_or_default();
        group = group.item(
            SettingItem::new(title, field)
                .id(entry.id)
                .keywords([tr("Keyboard Shortcuts").to_owned(), key]),
        );
    }
    let draft = draft.clone();
    page(tr("Keyboard Shortcuts"), KitIcon::Keyboard, group).title_suffix(move |_, cx| {
        let changed = draft.read(cx).entries().iter().any(|e| e.key != e.default);
        let draft = draft.clone();
        Button::new("reset-keys")
            .small()
            .ghost()
            .icon(IconName::Undo2)
            .label(tr("Reset all"))
            .disabled(!changed)
            .on_click(move |_, win, cx| {
                draft.update(cx, |bindings, cx| {
                    bindings.reset();
                    cx.notify();
                });
                win.refresh();
            })
    })
}

fn assign(
    draft: &Entity<Bindings>,
    index: usize,
    key: Option<Keystroke>,
    win: &mut Window,
    cx: &mut App,
) {
    draft.update(cx, |bindings, cx| {
        bindings.assign(index, key);
        cx.notify();
    });
    win.refresh();
}

fn record(
    draft: Entity<Bindings>,
    index: usize,
    initial: Option<Keystroke>,
    window: &mut Window,
    cx: &mut App,
) {
    let candidate = cx.new(|_| initial);
    let input = candidate.clone();
    // Intercept before dispatch, including combinations already bound to Close
    // or Quit. Keep the subscription alive only while this dialog is open.
    let capture = cx.intercept_keystrokes(move |event, win, cx| {
        let key = &event.keystroke;
        if key.is_modifier_key()
            || (!key.modifiers.modified() && matches!(key.key.as_str(), "escape" | "enter" | "tab"))
            || (key.key == "tab" && key.modifiers == Modifiers::shift())
        {
            return;
        }
        cx.stop_propagation();
        win.prevent_default();
        input.update(cx, |candidate, cx| {
            *candidate = shortcuts::recorded(key, cx);
            cx.notify();
        });
        win.refresh();
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        let _capture = &capture;
        let key = candidate.read(cx).clone();
        let bindings = draft.read(cx);
        let conflict = key.as_ref().and_then(|k| bindings.conflict(index, k));
        let shared = key
            .as_ref()
            .is_some_and(|k| shortcuts::widget_shortcut(k, cx));
        let draft = draft.clone();
        let candidate_key = key.clone();
        let confirm = move |_: &ClickEvent, win: &mut Window, cx: &mut App| {
            let Some(key) = candidate_key.clone() else {
                return false;
            };
            assign(&draft, index, Some(key), win, cx);
            true
        };
        let submit = confirm.clone();
        dialog
            .centered()
            .w(px(450.))
            .title(tr(bindings.entries()[index].title))
            .child(
                col()
                    .gap_3()
                    .child(tr(
                        "Press a key with Ctrl, Alt or Command, or press F1–F24.",
                    ))
                    .child(
                        row()
                            .justify_center()
                            .h(px(48.))
                            .rounded_md()
                            .bg(rgb(INK))
                            .child(
                                key.clone()
                                    .map(Kbd::new)
                                    .unwrap_or_else(|| Kbd::label(tr("Press shortcut…"))),
                            ),
                    )
                    .when(shared, |el| {
                        el.child(div().text_sm().text_color(rgb(DIRTY)).child(tr(
                            "Some controls already use this shortcut and may take priority.",
                        )))
                    })
                    .when_some(conflict, |el, other| {
                        el.child(
                            div()
                                .text_sm()
                                .text_color(rgb(DIRTY))
                                .child(i18n::interpolate(
                                    "Assigning this shortcut will remove it from {}.",
                                    &[&tr(other.title)],
                                )),
                        )
                    }),
            )
            .on_ok(confirm)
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
                    .child(
                        Button::new("assign")
                            .primary()
                            .label(tr("Assign"))
                            .tooltip_with_action(
                                tr("Assign"),
                                &gpui_component::dialog::Confirm { secondary: false },
                                Some("Dialog"),
                            )
                            .disabled(key.is_none())
                            .on_click(move |event, win, cx| {
                                if submit(event, win, cx) {
                                    win.close_dialog(cx);
                                }
                            }),
                    ),
            )
    });
}
