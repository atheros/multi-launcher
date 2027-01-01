use super::*;
use crate::{
    profile_edit::{self, Files},
    profiles::{LOCAL, Profile, SHARED},
};
use serde_json::json;

impl Launcher {
    pub(super) fn profile_tools(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let owner = cx.weak_entity();
        Button::new("profiles")
            .ghost()
            .small()
            .label(tr("Add profile…"))
            .icon(IconName::Plus)
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |mut menu, win, cx| {
                for (local, title) in [
                    (false, tr("Shared profile")),
                    (true, tr("Personal profile")),
                ] {
                    let owner = owner.clone();
                    menu = menu.submenu(title, win, cx, move |mut menu, _, _| {
                        for (title, kind) in [
                            (tr("Local shell"), "local"),
                            ("WSL", "wsl"),
                            (tr("SSH connection"), "ssh"),
                            (tr("Docker shell"), "docker"),
                            (tr("Custom program"), "custom"),
                        ] {
                            let owner = owner.clone();
                            menu =
                                menu.item(PopupMenuItem::new(title).on_click(move |_, win, cx| {
                                    let _ = owner.update(cx, |app, cx| {
                                        app.profile_form(local, kind, None, "New", win, cx)
                                    });
                                }));
                        }
                        menu
                    });
                }
                menu = menu.separator();
                for file in [SHARED, LOCAL] {
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(format!("{} · {file}", tr("View"))).on_click(
                            move |_, _, cx| {
                                let _ = owner.update(cx, |app, cx| {
                                    let Some(path) = app.selected.as_ref().map(|p| p.join(file))
                                    else {
                                        return;
                                    };
                                    if !path.is_file() {
                                        app.notices.push(i18n::interpolate(
                                            "Add a profile to create {}",
                                            &[&file],
                                        ));
                                        cx.notify();
                                        return;
                                    }
                                    if let Some(name) = app
                                        .repo()
                                        .and_then(|r| path.strip_prefix(r).ok())
                                        .and_then(|p| p.to_str())
                                        .map(|s| s.replace('\\', "/"))
                                    {
                                        app.switch_mode(Mode::Files, cx);
                                        app.load_file(name, cx);
                                        app.reveal_file(cx);
                                    }
                                });
                            },
                        ),
                    );
                }
                menu
            })
    }
    pub(super) fn profile_form(
        &mut self,
        local: bool,
        kind: &str,
        profile: Option<&Profile>,
        action: &'static str,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dir) = self.selected.clone() else {
            return;
        };
        let once = action == "Open";
        let files = if once {
            None
        } else {
            match Files::read(&dir) {
                Ok(files) => Some(files),
                Err(e) => {
                    self.notices.push(format!("{e:#}"));
                    cx.notify();
                    return;
                }
            }
        };
        let mut old = None;
        let mut row = json!({"type":kind});
        if once {
            row = json!({"id":"temporary","name":if kind=="ssh"{"SSH"}else{"Custom"},"type":kind});
        }
        if kind == "docker" {
            row = json!({"type":"custom","id":"docker","name":"Docker","program":"docker","args":["exec","-it","container","sh"]});
        }
        if let Some(profile) = profile {
            if action == "Duplicate" {
                row = profile_edit::duplicate(profile);
            } else if let Some(entry) = files.as_ref().and_then(|f| f.entry(local, &profile.id)) {
                row = entry.clone();
                old = Some(profile.id.clone());
            } else if action == "Edit" && local {
                row = json!({"id":profile.id});
            } else {
                self.notices
                    .push(tr("No matching entry in this file").into());
                cx.notify();
                return;
            }
        }
        let file = if local { LOCAL } else { SHARED };
        let path = dir.join(file);
        let title = if once {
            format!("{} · {kind}", tr("New Terminal"))
        } else {
            format!(
                "{} · {} ({})",
                tr("Profile"),
                tr(action),
                row["type"].as_str().unwrap_or(kind)
            )
        };
        let remove = action == "Remove";
        let mut fields = vec![];
        if !remove {
            for (key, label) in profile_edit::fields(row["type"].as_str().unwrap_or(kind)) {
                if once && matches!(key, "id" | "platforms") {
                    continue;
                }
                let input = cx.new(|cx| {
                    InputState::new(win, cx).default_value(profile_edit::display(&row, key))
                });
                fields.push((key, label, input));
            }
        }
        let error = cx.new(|_| String::new());
        let owner = cx.weak_entity();
        win.open_dialog(cx, move |dialog, win, cx| {
            let mut form = col()
                .id("profile-form")
                .max_h((win.viewport_size().height - px(268.)).max(px(120.)))
                .overflow_y_scroll()
                .gap_2();
            for pair in fields.chunks(2) {
                let mut line = super::row().items_start();
                for (_, name, input) in pair {
                    line = line.child(
                        col()
                            .flex_1()
                            .gap_1()
                            .child(label(*name))
                            .child(Input::new(input).small()),
                    );
                }
                form = form.child(line);
            }
            let owner = owner.clone();
            let fields = fields.clone();
            let original = row.clone();
            let old = old.clone();
            let files = files.clone();
            let path = path.clone();
            let msg = error.read(cx).clone();
            let error = error.clone();
            let save = Button::new("save-profile").label(if remove {
                tr("Remove")
            } else if once {
                tr("Review & open")
            } else {
                tr("Save profile")
            });
            let save = if remove {
                save.danger()
            } else {
                save.primary()
            };
            let submit = save.on_click(move |_, win, cx| {
                let result = owner.update(cx, |app, cx| -> anyhow::Result<()> {
                    let updated = if remove {
                        None
                    } else {
                        let values = fields
                            .iter()
                            .map(|(key, _, input)| (*key, input.read(cx).value().to_string()))
                            .collect();
                        Some(profile_edit::change(&original, values)?)
                    };
                    if let Some(files) = &files {
                        let dirty = app
                            .explorer
                            .documents
                            .get(&path)
                            .is_some_and(|doc| doc.dirty);
                        anyhow::ensure!(!dirty, tr("Save the open draft before editing profiles"));
                        files.save(local, old.as_deref(), updated)?;
                        if app.selected.as_ref() == Some(&files.dir) {
                            app.select(files.dir.clone(), cx);
                        }
                        win.close_dialog(cx);
                    } else if let Some(mut value) = updated {
                        if let Some(host) = value["host"].as_str() {
                            value["id"] = json!(format!("ssh-{}", host.replace(['.', ':'], "-")));
                        }
                        let doc = json!({"version":1,"terminals":[value]});
                        let profiles = profiles::merge(&doc, &serde_json::Value::Null)?;
                        win.close_dialog(cx);
                        app.open_profile(&profiles[0], profiles::Action::Open, true, win, cx);
                    }
                    Ok(())
                });
                if let Ok(Err(e)) = result {
                    error.update(cx, |msg, _| *msg = format!("{e:#}"));
                    win.refresh();
                }
            });
            let cancel = Button::new("cancel")
                .label(tr("Cancel"))
                .on_click(|_, win, cx| win.close_dialog(cx));
            dialog
                .centered()
                .w(px(560.))
                .title(title.clone())
                .child(muted(if once { tr("Temporary session") } else { file }))
                .when(local, |d| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .child(tr(
                                "Keep this file out of Git. Blank overrides inherit shared values.",
                            ))
                            .text_color(rgb(DIRTY)),
                    )
                })
                .when(remove, |d| {
                    d.child(div().child(i18n::interpolate(
                        "Remove {}? Open sessions stay connected.",
                        &[&row["id"]],
                    )))
                })
                .when(!remove, |d| d.child(form))
                .when(!msg.is_empty(), |d| {
                    d.child(div().text_color(rgb(RED)).child(msg))
                })
                .footer(super::row().child(cancel).child(submit))
        });
    }
}
