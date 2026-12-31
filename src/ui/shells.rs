use super::*;
use crate::profiles::{Action, Profile};

impl Launcher {
    fn choose_tab(&mut self, id: usize, win: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.terminals.tabs.get(&id) {
            let path = tab.path.clone();
            if let Some(c) = &tab.console {
                win.focus(&c.view.focus_handle(cx), cx);
            }
            self.terminals.select(path, id);
            self.switch_mode(Mode::Terminals, cx);
        }
    }

    pub fn rename_tab(&self, id: usize, win: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.terminals.tabs.get(&id) else {
            return;
        };
        let input = cx.new(|cx| InputState::new(win, cx).default_value(tab.title.clone()));
        let owner = cx.weak_entity();
        win.open_dialog(cx, move |dialog, _, _| {
            let input = input.clone();
            let owner = owner.clone();
            dialog
                .centered()
                .title(tr("Rename terminal"))
                .child(Input::new(&input))
                .footer(
                    Button::new("rename")
                        .primary()
                        .label(tr("Rename"))
                        .on_click(move |_, win, cx| {
                            let name = input.read(cx).value().trim().to_owned();
                            if name.is_empty() {
                                return;
                            }
                            let _ = owner.update(cx, |app, cx| {
                                if let Some(t) = app.terminals.tabs.get_mut(&id) {
                                    t.title = name;
                                    cx.notify();
                                }
                            });
                            win.close_dialog(cx);
                        }),
                )
        });
    }

    pub(super) fn terminal_list(&self, path: &PathBuf, cx: &mut Context<Self>) -> Div {
        let choices = self.terminals.choices.clone();
        let default = self.workspace.shell.clone();
        let owner = cx.weak_entity();
        let header = bar()
            .gap_1()
            .child(
                text(tr("Terminals"))
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                Button::new("new-terminal")
                    .ghost()
                    .small()
                    .icon(IconName::Plus)
                    .tooltip_with_action(tr("New Terminal"), &Command::NewShell, Some("Launcher"))
                    .on_click(cx.listener(|app, _, win, cx| app.new_shell(None, win, cx))),
            )
            .child(
                Button::new("pick-shell")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronDown)
                    .tooltip(tr("Choose shell"))
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, win, cx| {
                        for choice in &choices {
                            let choice = choice.clone();
                            let owner = owner.clone();
                            menu = menu.item(PopupMenuItem::new(choice.name.clone()).on_click(
                                move |_, win, cx| {
                                    let _ = owner.update(cx, |app, cx| {
                                        app.new_shell(Some(choice.clone()), win, cx)
                                    });
                                },
                            ));
                        }
                        menu = menu.separator();
                        for (title, kind) in [
                            (tr("SSH connection…"), "ssh"),
                            (tr("Docker shell…"), "docker"),
                            (tr("Custom program…"), "custom"),
                        ] {
                            let owner = owner.clone();
                            menu =
                                menu.item(PopupMenuItem::new(title).on_click(move |_, win, cx| {
                                    let _ = owner.update(cx, |app, cx| {
                                        app.profile_form(false, kind, None, "Open", win, cx)
                                    });
                                }));
                        }
                        let choices = choices.clone();
                        let owner = owner.clone();
                        let default = default.clone();
                        menu.separator().submenu(
                            tr("Default shell"),
                            win,
                            cx,
                            move |mut menu, _, _| {
                                for (i, c) in choices.iter().enumerate() {
                                    let name = c.name.clone();
                                    let owner = owner.clone();
                                    menu = menu.item(
                                        PopupMenuItem::new(name.clone())
                                            .checked(
                                                default == name || default.is_empty() && i == 0,
                                            )
                                            .on_click(move |_, _, cx| {
                                                let _ = owner.update(cx, |app, cx| {
                                                    app.workspace.shell = name.clone();
                                                    app.save();
                                                    cx.notify();
                                                });
                                            }),
                                    );
                                }
                                menu
                            },
                        )
                    }),
            );
        let mut list = col()
            .id("shell-list")
            .flex_1()
            .overflow_y_scroll()
            .p_2()
            .gap_1();
        if let Some(error) = &self.terminals.profiles.error {
            list = list.child(div().text_color(rgb(DIRTY)).text_sm().child(error.clone()));
        }
        for remote in [false, true] {
            let mut first = true;
            for (ix, p) in self
                .terminals
                .profiles
                .entries
                .iter()
                .enumerate()
                .filter(|(_, p)| p.supported() && (p.kind == "ssh") == remote)
            {
                if first {
                    list =
                        list.child(label(if remote { tr("REMOTE") } else { tr("LOCAL") }).pt_2());
                    first = false;
                }
                let profile = p.clone();
                let target = p.clone();
                let owner = cx.weak_entity();
                let attached = self.terminals.tabs.values().any(|t| {
                    t.live
                        && t.path == *path
                        && !t.spec.kill
                        && t.spec.profile.as_ref().is_some_and(|v| v.id == p.id)
                });
                list = list.child(
                    row()
                        .id(("profile", ix))
                        .px_2()
                        .py_2()
                        .rounded_md()
                        .hover(|s| s.bg(rgb(HOVER)))
                        .cursor_pointer()
                        .child(icon("square-terminal", tint(p)))
                        .child(text(p.name.clone()).flex_1())
                        .when(p.persistent(), |s| s.child(muted("tmux")))
                        .when(attached, |s| s.child(dot(RUN)))
                        .tooltip(project_tip(if remote {
                            p.destination()
                        } else {
                            p.kind.clone()
                        }))
                        .on_click(cx.listener(move |app, _, win, cx| {
                            app.open_profile(&profile, Action::Open, false, win, cx)
                        }))
                        .context_menu(move |mut menu, _, _| {
                            for (title, action) in [
                                (tr("Open another terminal"), Action::Open),
                                (tr("Open without tmux"), Action::Plain),
                                (tr("Kill tmux session…"), Action::Kill),
                            ] {
                                if action != Action::Open && !target.persistent() {
                                    continue;
                                }
                                let owner = owner.clone();
                                let p = target.clone();
                                let item = PopupMenuItem::new(title).on_click(move |_, win, cx| {
                                    let _ = owner.update(cx, |app, cx| {
                                        app.open_profile(&p, action, true, win, cx)
                                    });
                                });
                                menu = menu.item(if action == Action::Kill {
                                    item.danger()
                                } else {
                                    item
                                });
                            }
                            menu = menu.separator();
                            for (title, action, local) in [
                                (tr("Edit shared profile…"), "Edit", false),
                                (tr("Edit personal profile…"), "Edit", true),
                                (tr("Duplicate to personal…"), "Duplicate", true),
                                (tr("Remove personal entry…"), "Remove", true),
                                (tr("Remove shared entry…"), "Remove", false),
                            ] {
                                let p = target.clone();
                                let owner = owner.clone();
                                menu = menu.item(PopupMenuItem::new(title).on_click(
                                    move |_, win, cx| {
                                        let _ = owner.update(cx, |app, cx| {
                                            app.profile_form(
                                                local,
                                                &p.kind,
                                                Some(&p),
                                                action,
                                                win,
                                                cx,
                                            )
                                        });
                                    },
                                ));
                            }
                            menu
                        }),
                );
            }
        }
        if self.terminals.tabs.values().any(|t| &t.path == path) {
            list = list.child(label(tr("SESSIONS")).pt_2());
        }
        for (&id, tab) in self.terminals.tabs.iter().filter(|(_, t)| &t.path == path) {
            let owner = cx.weak_entity();
            let active = self.active_tab() == Some(id);
            let close = if tab.spec.session.is_some() && !tab.spec.kill {
                tr("Detach")
            } else {
                tr("Close")
            };
            let kill = tab.spec.kill;
            list = list.child(
                row()
                    .id(("terminal", id))
                    .rounded_md()
                    .py_1()
                    .pl_2()
                    .flex_shrink_0()
                    .cursor_pointer()
                    .when(active, |s| s.bg(rgb(SELECT)))
                    .when(!active, |s| s.hover(|s| s.bg(rgb(HOVER))))
                    .child(icon("square-terminal", if tab.live { RUN } else { DIM }))
                    .when(tab.unread_failure, |s| s.child(dot(RED)))
                    .child(text(tab.title.clone()).flex_1())
                    .child(
                        icon_button(("close-tab", id), "close", close, MUTED).on_click(
                            cx.listener(move |app, _, win, cx| {
                                cx.stop_propagation();
                                app.close_tab(id, false, win, cx);
                            }),
                        ),
                    )
                    .tooltip(project_tip(tr(&tab.status).to_owned()))
                    .on_click(cx.listener(move |app, event: &ClickEvent, win, cx| {
                        app.choose_tab(id, win, cx);
                        if event.click_count() == 2 {
                            app.rename_tab(id, win, cx);
                        }
                    }))
                    .context_menu(move |mut menu, _, cx| {
                        for action in ["Rename…", "Duplicate", "Restart", close] {
                            if kill && matches!(action, "Duplicate" | "Restart") {
                                continue;
                            }
                            let owner = owner.clone();
                            let title = if action == "Rename…" {
                                menus::shortcut_label(tr(action), &Command::RenameShell, cx)
                            } else {
                                tr(action).to_owned()
                            };
                            menu =
                                menu.item(PopupMenuItem::new(title).on_click(move |_, win, cx| {
                                    let _ = owner.update(cx, |app, cx| match action {
                                        "Rename…" => app.rename_tab(id, win, cx),
                                        "Duplicate" => {
                                            if let Some(spec) =
                                                app.terminals.tabs.get(&id).map(|t| t.spec.clone())
                                            {
                                                app.new_shell(Some(spec), win, cx);
                                            }
                                        }
                                        _ => app.close_tab(id, action == "Restart", win, cx),
                                    });
                                }));
                        }
                        menu
                    }),
            );
        }
        col()
            .size_full()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(EDGE))
            .child(header)
            .child(list)
            .child(self.profile_tools(cx))
            .child(
                button(
                    "reload-profiles",
                    "refresh-cw",
                    tr("Reload profiles"),
                    MUTED,
                )
                .on_click(cx.listener(|app, _, _, cx| {
                    if let Some(path) = app.selected.clone() {
                        app.select(path, cx);
                    }
                })),
            )
    }

    pub(super) fn terminal_content(&self, cx: &mut Context<Self>) -> Div {
        let Some(id) = self.active_tab() else {
            return col()
                .size_full()
                .items_center()
                .justify_center()
                .gap_3()
                .child(icon("square-terminal", BLUE).size(px(32.)))
                .child(text(tr("Open a shell in this project")))
                .child(
                    button("launch-shell", "plus", tr("New Terminal"), ON_BLUE)
                        .tooltip(command_tip(tr("New Terminal"), Command::NewShell))
                        .bg(rgb(BLUE))
                        .on_click(cx.listener(|app, _, win, cx| app.new_shell(None, win, cx))),
                );
        };
        let path = &self.terminals.tabs[&id].path;
        let split = self.terminals.splits.get(path).copied();
        let mut controls = bar().h(px(36.)).bg(rgb(HEADER)).gap_1().child(
            muted(if split.is_some() {
                tr("Split terminals")
            } else {
                tr("Terminal")
            })
            .flex_1(),
        );
        for (stacked, icon, hint) in [
            (false, "columns-2", tr("Side by side")),
            (true, "rows-2", tr("Stack vertically")),
        ] {
            controls = controls.child(
                icon_button(
                    icon,
                    icon,
                    hint,
                    if split.is_some_and(|p| p.stacked == stacked) {
                        BLUE
                    } else {
                        MUTED
                    },
                )
                .on_click(
                    cx.listener(move |app, _, win, cx| app.split_terminal(id, stacked, win, cx)),
                ),
            );
        }
        if split.is_some() {
            controls = controls.child(
                icon_button("unsplit", "close", tr("Show only selected terminal"), MUTED).on_click(
                    cx.listener(|app, _, _, cx| {
                        if let Some(path) = &app.selected {
                            app.terminals.splits.remove(path);
                            cx.notify();
                        }
                    }),
                ),
            );
        }
        controls = controls.child(
            command_icon(
                "maximize-terminal",
                if self.panels.maximized {
                    "minimize"
                } else {
                    "maximize"
                },
                tr("Maximize or restore"),
                MUTED,
                Command::Maximize,
            )
            .on_click(cx.listener(|app, _, win, cx| app.execute(Command::Maximize, win, cx))),
        );
        let panel = col().size_full().child(controls);
        if let Some(pair) = split {
            let group = if pair.stacked {
                gpui_component::resizable::v_resizable(("terminal-stack", pair.first))
            } else {
                h_resizable(("terminal-pair", pair.first))
            };
            panel.child(
                div().flex_1().min_h_0().min_w_0().child(
                    group
                        .child(resizable_panel().child(self.pane(pair.first, cx)))
                        .child(resizable_panel().child(self.pane(pair.second, cx))),
                ),
            )
        } else {
            panel.child(div().flex_1().min_h_0().child(self.pane(id, cx)))
        }
    }
    pub fn split_terminal(
        &mut self,
        id: usize,
        stacked: bool,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.selected.clone() else {
            return;
        };
        if let Some(pair) = self.terminals.splits.get_mut(&path) {
            pair.stacked = stacked;
            cx.notify();
            return;
        }
        let other = self
            .terminals
            .tabs
            .iter()
            .rev()
            .find(|(i, t)| **i != id && t.path == path && t.live)
            .map(|(&i, _)| i);
        let second = if let Some(other) = other {
            other
        } else {
            self.new_shell(None, win, cx);
            let Some(other) = self.active_tab().filter(|i| *i != id) else {
                return;
            };
            other
        };
        self.terminals.splits.insert(
            path,
            terminals::Split {
                first: id,
                second,
                stacked,
            },
        );
        cx.notify();
    }
    fn pane(&self, id: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = &self.terminals.tabs[&id];
        let active = self.active_tab() == Some(id);
        let mut panel = col().size_full().bg(rgb(INK)).child(
            bar()
                .h(px(37.))
                .px_2()
                .gap_1()
                .bg(rgb(if active { SELECT } else { PANEL }))
                .child(text(tab.title.clone()).flex_1())
                .when_some(tab.spec.session.as_ref(), |s, name| {
                    s.child(muted(format!("tmux · {name}")).max_w(px(112.)))
                })
                .child(
                    muted(tr(&tab.status).to_owned()).text_color(rgb(if tab.live {
                        RUN
                    } else {
                        MUTED
                    })),
                )
                .when(!tab.spec.kill, |s| {
                    s.child(
                        icon_button(
                            "restart-terminal",
                            "rotate-cw",
                            if tab.spec.profile.as_ref().is_some_and(|p| p.kind == "ssh") {
                                tr("Reconnect")
                            } else {
                                tr("Restart shell")
                            },
                            BLUE,
                        )
                        .on_click(
                            cx.listener(move |app, _, win, cx| app.close_tab(id, true, win, cx)),
                        ),
                    )
                })
                .child(
                    icon_button(
                        "close-pane",
                        "close",
                        if tab.spec.session.is_some() {
                            tr("Detach")
                        } else {
                            tr("Close")
                        },
                        MUTED,
                    )
                    .on_click(
                        cx.listener(move |app, _, win, cx| app.close_tab(id, false, win, cx)),
                    ),
                ),
        );
        if let Some(p) = &tab.spec.profile
            && (p.kind == "ssh" || p.environment.is_some())
        {
            panel = panel.child(
                row()
                    .px_3()
                    .py_1()
                    .bg(rgb(HEADER))
                    .text_color(rgb(tint(p)))
                    .child(text(format!(
                        "{}   {}",
                        p.environment.as_deref().unwrap_or("SSH").to_uppercase(),
                        p.destination()
                    ))),
            );
        }
        if let Some(console) = &tab.console {
            if self.finding == Some(Target::Tab(id)) {
                panel = panel.child(self.find_bar(console, cx));
            }
            panel = panel.child(Self::terminal_surface(console, None, cx));
        } else if !tab.live {
            panel = panel.child(
                div()
                    .p_3()
                    .text_color(rgb(RED))
                    .child(tr(&tab.status).to_owned()),
            );
        }
        div()
            .id(("terminal-pane", id))
            .size_full()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, _, _, cx| {
                    if let Some(path) = app.selected.clone() {
                        app.terminals.select(path, id);
                        cx.notify();
                    }
                }),
            )
            .child(panel)
    }
}

fn tint(profile: &Profile) -> Tone {
    match profile
        .environment
        .as_deref()
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("production" | "prod") => RED,
        Some("staging") => DIRTY,
        Some("test") => Tone(0xbca3ff, 0x6330a5),
        _ => BLUE,
    }
}
impl Launcher {
    pub(super) fn open_profile(
        &mut self,
        profile: &Profile,
        action: Action,
        another: bool,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.selected.clone() else {
            return;
        };
        let Some(default) = self
            .terminals
            .choices
            .iter()
            .find(|c| c.name == self.workspace.shell)
            .or_else(|| self.terminals.choices.first())
        else {
            return;
        };
        self.notice.clear();
        let mut spec = match profile.plan(&path, default, action) {
            Ok(spec) => spec,
            Err(e) => {
                self.notice = format!("{e:#}");
                cx.notify();
                return;
            }
        };
        if !another
            && let Some((&id, _)) = self.terminals.tabs.iter().find(|(_, t)| {
                t.path == path
                    && t.live
                    && profiles::fingerprint(&path, &t.spec) == profiles::fingerprint(&path, &spec)
            })
        {
            self.choose_tab(id, win, cx);
            return;
        }
        let key = profiles::fingerprint(&path, &spec);
        if !spec.kill && self.workspace.trusted_profiles.contains(&key) {
            self.new_shell(Some(spec), win, cx);
            return;
        }
        let title = if spec.kill {
            spec.name = format!("End {}", spec.name);
            tr("Kill tmux session for all clients?")
        } else {
            tr("Trust and launch this profile?")
        };
        let summary = format!(
            "{}  {}\n{}  {}\n{}  {:?}\n{}  {:?}",
            tr("Project"),
            path.display(),
            tr("Working directory"),
            path.join(&spec.cwd).display(),
            tr("Executable"),
            spec.program,
            tr("Arguments"),
            spec.args
        );
        let owner = cx.weak_entity();
        win.open_dialog(cx, move |dialog, _, _| {
            let owner = owner.clone();
            let spec = spec.clone();
            let key = key.clone();
            let path = path.clone();
            let confirm = Button::new("trust-terminal").label(if spec.kill {
                tr("Kill session")
            } else {
                tr("Trust & open")
            });
            let confirm = if spec.kill {
                confirm.danger()
            } else {
                confirm.primary()
            };
            dialog
                .centered()
                .w(px(560.))
                .title(title)
                .child(
                    div()
                        .id("review-command")
                        .max_h(px(260.))
                        .overflow_y_scroll()
                        .child(summary.clone()),
                )
                .footer(
                    row()
                        .child(
                            Button::new("cancel-launch")
                                .label(tr("Cancel"))
                                .on_click(|_, win, cx| win.close_dialog(cx)),
                        )
                        .child(confirm.on_click(move |_, win, cx| {
                            win.close_dialog(cx);
                            let _ = owner.update(cx, |app, cx| {
                                if app.selected.as_ref() != Some(&path) {
                                    return;
                                }
                                if !spec.kill {
                                    app.workspace.trusted_profiles.insert(key.clone());
                                    app.save();
                                }
                                app.new_shell(Some(spec.clone()), win, cx);
                            });
                        })),
                )
        });
    }
}
