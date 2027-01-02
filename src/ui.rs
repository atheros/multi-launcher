mod image_view;
mod markdown;
mod notices;
pub(crate) use notices::Notices;
mod profile_form;
mod runner_dialog;
pub(super) use runner_dialog::RunnerAction;
mod settings;
mod setup;
mod shells;
mod tools;
pub(super) mod update_dialog;
use super::*;
use gpui_component::{
    IconName, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    input::Input,
    list::ListItem,
    menu::{ContextMenuExt, DropdownMenu, PopupMenuItem},
    resizable::{h_resizable, resizable_panel},
    tooltip::Tooltip,
    tree::tree,
};
use menus::Command;
pub(super) use setup::Step;
use terminals::Target;

// Keep both variants in callbacks so open menus and dialogs follow theme changes.
#[derive(Clone, Copy, PartialEq)]
struct Tone(u32, u32);
const INK: Tone = Tone(0x101217, 0xffffff);
const PANEL: Tone = Tone(0x171a21, 0xf6f8fc);
const HEADER: Tone = Tone(0x1c2028, 0xeef2f8);
const EDGE: Tone = Tone(0x2b303b, 0xcdd5e1);
const HOVER: Tone = Tone(0x272d38, 0xe4eaf3);
const WHITE: Tone = Tone(0xe6eaf2, 0x182338);
const MUTED: Tone = Tone(0x969fb2, 0x4c5d76);
const DIM: Tone = Tone(0x566074, 0x68768b);
const BLUE: Tone = Tone(0x78a9ff, 0x1555ac);
const SELECT: Tone = Tone(0x233653, 0xd7e6ff);
const RUN: Tone = Tone(0x50cfe6, 0x006678);
const DIRTY: Tone = Tone(0xf2b962, 0x894d00);
const GREEN: Tone = Tone(0x73c991, 0x287a37);
const RED: Tone = Tone(0xff858d, 0xae2435);
const ON_BLUE: Tone = Tone(0x0b1b31, 0xffffff);
const BLUE_HOVER: Tone = Tone(0x9ac1ff, 0x103f85);

thread_local! {
    // The launcher has one theme and builds all elements on the GPUI thread.
    static DARK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn rgb(tone: Tone) -> Rgba {
    gpui::rgb(if DARK.get() { tone.0 } else { tone.1 })
}

pub fn set_font(size: u8, cx: &mut App) {
    let mut settings = boltz_terminal::TerminalSettings::get_global(cx).clone();
    settings.font_size = px(size.clamp(9, 32) as f32);
    cx.set_global(settings);
    cx.refresh_windows();
}

pub fn set_theme(preference: Option<ThemeMode>, window: &mut Window, cx: &mut App) {
    let mode = preference.unwrap_or_else(|| window.appearance().into());
    DARK.set(mode.is_dark());
    Theme::change(mode, Some(window), cx);
    Theme::update(cx, |theme| theme.colors.success = rgb(RUN).into());
    use boltz_terminal::{TerminalColors, TerminalTheme};
    let mut theme = TerminalTheme::default();
    if !mode.is_dark() {
        theme.colors = TerminalColors::light();
    }
    theme.colors.background = rgb(INK).into();
    theme.colors.foreground = rgb(WHITE).into();
    theme.colors.cursor = rgb(BLUE).into();
    cx.set_global(theme);
}

pub fn configure(cx: &mut App) {
    use boltz_terminal::TerminalSettings;
    let mut settings = TerminalSettings::get_global(cx).clone();
    settings.font_size = px(14.);
    settings.shell_integration = false;
    settings.osc52_clipboard = false;
    cx.set_global(settings);
}

fn row() -> Div {
    div().flex().flex_row().items_center().gap_2()
}
fn language_picker(
    code: &str,
    select: impl Fn(&'static str, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let current = i18n::language(code);
    row().justify_between().child(label(tr("Language"))).child(
        Button::new("language")
            .label(i18n::LANGUAGES[current].1)
            .icon(IconName::ChevronDown)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for (i, (code, name)) in i18n::LANGUAGES.into_iter().enumerate() {
                    let select = select.clone();
                    menu = menu.item(
                        PopupMenuItem::new(name)
                            .checked(i == current)
                            .on_click(move |_, win, cx| select(code, win, cx)),
                    );
                }
                menu
            }),
    )
}
fn col() -> Div {
    div().flex().flex_col().min_h_0().min_w_0()
}
fn icon(name: &str, color: Tone) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(15.))
        .flex_shrink_0()
        .text_color(rgb(color))
}
fn text(s: impl Into<SharedString>) -> Div {
    div().min_w_0().truncate().child(s.into())
}
fn muted(s: impl Into<SharedString>) -> Div {
    text(s).text_color(rgb(MUTED)).text_size(px(12.))
}
fn label(s: impl Into<SharedString>) -> Div {
    muted(s).font_weight(FontWeight::SEMIBOLD)
}
fn bar() -> Div {
    row()
        .h(px(48.))
        .px_3()
        .flex_shrink_0()
        .border_b_1()
        .border_color(rgb(EDGE))
}
fn button(id: impl Into<ElementId>, glyph: &str, title: &str, color: Tone) -> Stateful<Div> {
    row()
        .id(id)
        .h(px(29.))
        .px_2()
        .rounded_md()
        .flex_shrink_0()
        .justify_center()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .text_color(rgb(color))
        .hover(move |s| s.bg(rgb(if color == ON_BLUE { BLUE_HOVER } else { HOVER })))
        .active(|s| s.bg(rgb(SELECT)))
        .child(icon(glyph, color))
        .when(!title.is_empty(), |el| el.child(title.to_owned()))
}

fn icon_button(
    id: impl Into<ElementId>,
    glyph: &str,
    hint: impl Into<String>,
    color: Tone,
) -> Stateful<Div> {
    button(id, glyph, "", color).tooltip(project_tip(hint))
}

fn command_icon(
    id: impl Into<ElementId>,
    glyph: &str,
    hint: impl Into<String>,
    color: Tone,
    command: Command,
) -> Stateful<Div> {
    button(id, glyph, "", color).tooltip(command_tip(hint, command))
}

fn key_tip(
    text: &'static str,
    key: &'static str,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |win, cx| {
        Tooltip::new(text)
            .key_binding(Some(gpui_component::kbd::Kbd::new(
                Keystroke::parse(key).unwrap(),
            )))
            .build(win, cx)
    }
}

fn dot(color: Tone) -> Div {
    div()
        .size(px(7.))
        .rounded_full()
        .bg(rgb(color))
        .flex_shrink_0()
}

fn project_tip(text: impl Into<String>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    tip(text.into(), None)
}

fn command_tip(
    text: impl Into<String>,
    command: Command,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    tip(text.into(), Some(command))
}

fn tip(
    text: String,
    command: Option<Command>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |win, cx| {
        // A hover timer can expire after the user has opened the row menu.
        if win
            .context_stack()
            .iter()
            .any(|key| key.contains("PopupMenu"))
        {
            return cx.new(|_| EmptyView).into();
        }
        Tooltip::new(text.clone())
            .when_some(command.as_ref(), |tip, cmd| {
                tip.action(cmd, Some("Launcher"))
            })
            .build(win, cx)
    }
}

fn hint_icon(
    id: &'static str,
    glyph: &str,
    color: Tone,
    size: f32,
    hint: impl Into<String>,
) -> Stateful<Div> {
    row()
        .id(id)
        .w(px(18.))
        .h(px(24.))
        .justify_center()
        .flex_shrink_0()
        .child(icon(glyph, color).size(px(size)))
        .tooltip(project_tip(hint))
}

fn expand_slot(folder: bool, expanded: bool) -> Div {
    div().w(px(18.)).flex_shrink_0().when(folder, |slot| {
        let (arrow, hint) = if expanded {
            ("chevron-down", tr("Collapse"))
        } else {
            ("chevron-right", tr("Expand"))
        };
        slot.child(hint_icon("expand", arrow, MUTED, 13., hint))
    })
}

fn copy_item(label: impl Into<SharedString>, value: String) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .icon(IconName::Copy)
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
        })
}

impl Launcher {
    fn status_bar(&self, cx: &mut Context<Self>) -> Div {
        let repos = self.projects.iter().filter(|p| p.repo == p.path).count();
        let running = self.sessions.values().filter(|s| s.live).count();
        let color = if running > 0 { RUN } else { MUTED };
        row()
            .h(px(30.))
            .flex_shrink_0()
            .bg(rgb(HEADER))
            .border_t_1()
            .border_color(rgb(EDGE))
            .px_3()
            .child(muted(if self.scanning {
                tr("Scanning folders…").into()
            } else {
                i18n::interpolate(
                    "{} repositories  ·  {} subprojects",
                    &[&repos, &(self.projects.len() - repos)],
                )
            }))
            .child(div().flex_1())
            .when(self.panels.maximized, |el| {
                el.child(
                    button("restore", "minimize", tr("Restore Panels"), BLUE)
                        .tooltip(command_tip(tr("Restore Panels"), Command::Maximize))
                        .on_click(
                            cx.listener(|app, _, win, cx| app.execute(Command::Maximize, win, cx)),
                        ),
                )
            })
            .child(
                row()
                    .id("live")
                    .tooltip(command_tip(
                        tr("Running Projects"),
                        Command::Tab(Filter::Running),
                    ))
                    .gap_1()
                    .px_2()
                    .h_full()
                    .cursor_pointer()
                    .rounded_sm()
                    .hover(|s| s.bg(rgb(HOVER)))
                    .child(dot(color))
                    .child(
                        muted(i18n::interpolate("{} running", &[&running])).text_color(rgb(color)),
                    )
                    .on_click(cx.listener(|app, _, win, cx| {
                        app.execute(Command::Tab(Filter::Running), win, cx)
                    })),
            )
    }

    fn folder_list(&self, launcher: &Entity<Self>, height: f32) -> impl IntoElement + use<> {
        let live = self.sessions.values().any(|session| session.live);
        let roots = &self.workspace.roots;
        col()
            .id("roots")
            .mt_3()
            .max_h(px(height))
            .overflow_y_scroll()
            .rounded_md()
            .border_1()
            .border_color(rgb(EDGE))
            .bg(rgb(INK))
            .when(roots.is_empty(), |list| {
                list.child(
                    row()
                        .h(px(88.))
                        .justify_center()
                        .child(icon("folder-open", MUTED))
                        .child(muted(tr("No folders added"))),
                )
            })
            .children(roots.iter().enumerate().map(|(i, path)| {
                let owner = launcher.clone();
                let full_path = path.display().to_string();
                row()
                    .id(("root", i))
                    .h(px(60.))
                    .px_3()
                    .gap_3()
                    .flex_shrink_0()
                    .when(i > 0, |row| row.border_t_1().border_color(rgb(EDGE)))
                    .child(icon("folder-open", BLUE).size(px(18.)))
                    .child(
                        col()
                            .flex_1()
                            .id("path")
                            .child(text(projects::name(path)).font_weight(FontWeight::MEDIUM))
                            .child(muted(full_path.clone()))
                            .tooltip(project_tip(full_path.clone())),
                    )
                    .when(!live, |row| {
                        row.child(
                            Button::new(("remove", i))
                                .small()
                                .ghost()
                                .label(tr("Remove"))
                                .accessibility_label(format!("{} {full_path}", tr("Remove")))
                                .on_click(move |_, _, cx| {
                                    owner.update(cx, |app, cx| {
                                        app.workspace.roots.remove(i);
                                        app.folders_changed(cx);
                                    });
                                }),
                        )
                    })
            }))
    }

    pub(super) fn open_folders(launcher: Entity<Self>, window: &mut Window, cx: &mut App) {
        // Enter should dismiss the dialog, not remove the first folder.
        let done = cx.focus_handle();
        let initial_focus = done.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let app = launcher.read(cx);
            let live = app.sessions.values().any(|session| session.live);
            let list = app.folder_list(&launcher, 260.);
            let owner = launcher.clone();
            dialog
                .centered()
                .w(px(560.))
                .bg(rgb(PANEL))
                .border_color(rgb(EDGE))
                .text_color(rgb(WHITE))
                .text_size(px(14.))
                .title(tr("Project folders"))
                .child(muted(tr(
                    "Multi Launcher scans these folders and their subfolders for Git repositories.",
                )))
                .child(list)
                .when(live, |dialog| {
                    dialog.child(
                        row()
                            .mt_3()
                            .child(icon("circle-alert", DIRTY))
                            .child(muted(tr("Stop running scripts before removing folders."))),
                    )
                })
                .footer(
                    row()
                        .child(
                            Button::new("add-folder")
                                .icon(IconName::Plus)
                                .label(tr("Add folder"))
                                .tooltip_with_action(
                                    tr("Add Project Folder"),
                                    &Command::Add,
                                    Some("Launcher"),
                                )
                                .on_click(move |_, _, cx| {
                                    owner.update(cx, |app, cx| app.add_folder(cx))
                                }),
                        )
                        .child(div().flex_1())
                        .child(
                            Button::new("done")
                                .track_focus(&done)
                                .primary()
                                .label(tr("Done"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        ),
                )
        });
        initial_focus.focus(window, cx);
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        use navigation::Kind;
        let count = self.sessions.values().filter(|s| s.live).count();
        let scanning = self.scanning;
        let tree_view = self.tree_tabs.contains(&self.filter);
        let mut failures = HashSet::new();
        for path in self
            .sessions
            .iter()
            .filter(|(_, s)| s.unread_failure)
            .map(|(k, _)| &k.0)
            .chain(
                self.terminals
                    .tabs
                    .values()
                    .filter(|t| t.unread_failure)
                    .map(|t| &t.path),
            )
            .chain(
                self.repositories
                    .iter()
                    .filter(|(_, r)| r.unread_failure)
                    .map(|(path, _)| path),
            )
        {
            failures.insert(path.clone());
            if tree_view {
                failures.extend(path.ancestors().skip(1).map(PathBuf::from));
            }
        }
        let empty = self.tree.read(cx).entry(0).is_none();
        let owner = cx.weak_entity();
        let menu_owner = owner.clone();
        let rows = tree(&self.tree, move |ix, entry, selected, _, cx| {
            let item = entry.item();
            let path = std::path::Path::new(item.id.as_ref() as &str);
            let Some(entity) = owner.upgrade() else {
                return ListItem::new(ix);
            };
            let app = entity.read(cx);
            let Some(node) = app.nav.nodes.get(path) else {
                return ListItem::new(ix);
            };
            let tree = app.tree_tabs.contains(&app.filter);
            let (glyph, description) = match node.kind {
                Kind::Root => ("hard-drive", tr("Scan folder")),
                Kind::Folder => (
                    if entry.is_expanded() {
                        "folder-open"
                    } else {
                        "folder"
                    },
                    tr("Folder"),
                ),
                Kind::Repository => ("square-terminal", tr("Git repository")),
                Kind::Multi => ("network", tr("Git repository with subprojects")),
                Kind::Package => ("file-text", tr("Subproject")),
            };
            let tint = if selected {
                BLUE
            } else if matches!(node.kind, Kind::Multi | Kind::Root) {
                Tone(0xa6c5fa, 0x365985)
            } else {
                MUTED
            };
            let running = app
                .sessions
                .iter()
                .filter(|(k, s)| {
                    s.live
                        && if tree {
                            k.0.starts_with(path)
                        } else {
                            k.0 == path
                        }
                })
                .count();
            let mut line = row().flex_1().min_w_0().gap_0().h_full();
            if tree || entry.is_folder() {
                line = line.child(expand_slot(entry.is_folder(), entry.is_expanded()));
            }
            line = line
                .child(
                    hint_icon("kind", glyph, tint, 15., description)
                        .relative()
                        .when(failures.contains(path), |s| {
                            s.child(dot(RED).absolute().top_0().right_0())
                        }),
                )
                .child(
                    text(item.label.clone())
                        .text_size(px(13.))
                        .flex_1()
                        .mx_1()
                        .id("path")
                        .tooltip(project_tip(path.display().to_string())),
                );
            if app.filter == Filter::All && app.workspace.active.contains(path) {
                line = line.child(hint_icon(
                    "active",
                    "star-fill",
                    BLUE,
                    13.,
                    tr("In Favorites"),
                ));
            }
            if let Some(repo) = &node.repo {
                let (mark, color, tip) = match app.git.get(repo) {
                    Some(Some(true)) => (
                        "circle-alert",
                        DIRTY,
                        tr("Git · Uncommitted changes or untracked files"),
                    ),
                    Some(Some(false)) => ("circle-check", MUTED, tr("Git · Clean working tree")),
                    Some(None) => ("minus", DIM, tr("Git · Status unavailable")),
                    None => ("minus", DIM, tr("Git · Checking status…")),
                };
                line = line.child(hint_icon(
                    "git",
                    mark,
                    color,
                    14.,
                    format!("{tip} · {}", projects::name(repo)),
                ));
            }
            if running > 0 {
                line = line.child(hint_icon(
                    "live",
                    "play",
                    RUN,
                    13.,
                    format!("{} · {} ({running})", node.label, tr("Running Scripts")),
                ));
            } else if node.repo.is_some() {
                line = line.child(hint_icon(
                    "live",
                    "zzz",
                    MUTED,
                    16.,
                    tr("Idle · No scripts running"),
                ));
            }
            ListItem::new(ix)
                .h(px(32.))
                .pl(px(3. + entry.depth() as f32 * 13.))
                .pr_1()
                .rounded_md()
                .when(selected, |s| s.bg(rgb(SELECT)))
                .when(node.repo.is_some(), |row| {
                    let target = path.to_owned();
                    let owner = owner.clone();
                    row.on_click(move |event, window, cx| {
                        if event.click_count() == 2 {
                            let _ = owner.update(cx, |app, cx| {
                                app.select_project(
                                    target.clone(),
                                    Some((window.window_handle(), RunnerAction::Run)),
                                    cx,
                                );
                            });
                        }
                    })
                })
                .child(line)
        })
        .context_menu(move |_, entry, menu, _, cx| {
            let Some(entity) = menu_owner.upgrade() else {
                return menu;
            };
            let app = entity.read(cx);
            let path = PathBuf::from(entry.item().id.as_ref() as &str);
            let Some(node) = app.nav.nodes.get(&path) else {
                return menu;
            };
            let mut menu = menu;
            if node.repo.is_some() {
                let owner = menu_owner.clone();
                let target = path.clone();
                menu = menu.item(PopupMenuItem::new(tr("Choose default runner…")).on_click(
                    move |_, window, cx| {
                        let _ = owner.update(cx, |app, cx| {
                            app.select_project(
                                target.clone(),
                                Some((window.window_handle(), RunnerAction::Choose)),
                                cx,
                            );
                            app.rebuild(cx);
                        });
                    },
                ));
                let stars = app.filter == Filter::All;
                let (label, glyph) = if app.workspace.active.contains(&path) {
                    (
                        tr("Remove from Favorites"),
                        if stars {
                            IconName::StarOff
                        } else {
                            IconName::Minus
                        },
                    )
                } else {
                    (
                        tr("Add to Favorites"),
                        if stars {
                            IconName::Star
                        } else {
                            IconName::Plus
                        },
                    )
                };
                let target = path.clone();
                let owner = menu_owner.clone();
                menu = menu
                    .item(
                        PopupMenuItem::new(label)
                            .action(Box::new(Command::Favorite))
                            .icon(glyph)
                            .on_click(move |_, _, cx| {
                                let _ = owner
                                    .update(cx, |app, cx| app.toggle_active(target.clone(), cx));
                            }),
                    )
                    .separator();
            }
            let folder = path.clone();
            menu = menu.item(
                PopupMenuItem::new(tr(menus::OPEN_FOLDER))
                    .action(Box::new(Command::Folder))
                    .icon(IconName::FolderOpen)
                    .on_click(move |_, _, cx| cx.open_with_system(&folder)),
            );
            for (title, editor) in [
                (tr("Open in Terminal"), false),
                (tr("Open in Editor"), true),
            ] {
                let target = path.clone();
                let owner = menu_owner.clone();
                menu = menu.item(
                    PopupMenuItem::new(title)
                        .action(Box::new(if editor {
                            Command::Editor
                        } else {
                            Command::Terminal
                        }))
                        .on_click(move |_, _, cx| {
                            let _ = owner.update(cx, |app, cx| {
                                app.open_tool(&target, editor);
                                cx.notify();
                            });
                        }),
                );
            }
            menu = menu.separator().item(
                copy_item(tr("Copy Path"), path.display().to_string())
                    .action(Box::new(Command::CopyPath)),
            );
            if let Some(repo) = &node.repo {
                let owner = menu_owner.clone();
                let target = path.clone();
                let busy = app.repositories.get(repo).is_some_and(|s| s.busy.is_some());
                menu = menu.separator().item(
                    PopupMenuItem::new(tr("Pull · Fast-forward only"))
                        .disabled(busy)
                        .on_click(move |_, _, cx| {
                            let _ = owner.update(cx, |app, cx| {
                                app.select(target.clone(), cx);
                                app.rebuild(cx);
                                app.run_git(git::Action::Pull, cx);
                            });
                        }),
                );
                if repo != &path {
                    let root = repo.clone();
                    menu = menu
                        .item(
                            PopupMenuItem::new(tr("Open Git repository folder"))
                                .icon(IconName::Folder)
                                .on_click(move |_, _, cx| cx.open_with_system(&root)),
                        )
                        .item(
                            copy_item(tr("Copy Repository Path"), repo.display().to_string())
                                .action(Box::new(Command::CopyRepo)),
                        );
                }
                if let Some(link) = app.github.get(repo) {
                    let url = link.clone();
                    menu = menu
                        .separator()
                        .item(
                            PopupMenuItem::new(tr("Open on GitHub"))
                                .action(Box::new(Command::Github))
                                .icon(IconName::Github)
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                        )
                        .item(
                            copy_item(tr("Copy GitHub URL"), link.clone())
                                .action(Box::new(Command::CopyUrl)),
                        );
                }
            }
            menu
        });
        col()
            .size_full()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(EDGE))
            .child(
                bar()
                    .border_b_0()
                    .child(text(tr("Projects")).font_weight(FontWeight::SEMIBOLD))
                    .child(div().flex_1())
                    .child(
                        command_icon(
                            "scan",
                            "refresh-cw",
                            if scanning {
                                tr("Scanning…")
                            } else {
                                tr("Rescan Projects")
                            },
                            if scanning { BLUE } else { MUTED },
                            Command::Scan,
                        )
                        .on_click(
                            cx.listener(|app, _, win, cx| app.execute(Command::Scan, win, cx)),
                        ),
                    )
                    .child(
                        Button::new("project-options")
                            .ghost()
                            .small()
                            .icon(IconName::Ellipsis)
                            .tooltip(tr("Project options"))
                            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                                menu.menu(tr("Add Project Folder…"), Box::new(Command::Add))
                                    .menu(tr("Manage Project Folders…"), Box::new(Command::Folders))
                                    .separator()
                                    .menu_with_disabled(
                                        tr("Rescan Projects"),
                                        Box::new(Command::Scan),
                                        scanning,
                                    )
                                    .separator()
                                    .item(
                                        PopupMenuItem::new(tr("Flat List"))
                                            .checked(!tree_view)
                                            .action(Box::new(Command::Tree(false))),
                                    )
                                    .item(
                                        PopupMenuItem::new(tr("Tree"))
                                            .checked(tree_view)
                                            .action(Box::new(Command::Tree(true))),
                                    )
                            }),
                    ),
            )
            .child(
                div().px_3().child(
                    Input::new(&self.search)
                        .prefix(
                            row()
                                .id("find")
                                .child(icon("search", MUTED).size(px(15.)))
                                .tooltip(command_tip(
                                    tr("Find a project by name or path"),
                                    Command::FindProject,
                                )),
                        )
                        .cleanable(true),
                ),
            )
            .child(
                row().gap_1().p_3().children(
                    [
                        (Filter::Active, tr("Favorites")),
                        (Filter::Running, tr("Running")),
                        (Filter::All, tr("All")),
                    ]
                    .into_iter()
                    .map(|(filter, title)| {
                        let selected = filter == self.filter;
                        row()
                            .id(title)
                            .tooltip(command_tip(title, Command::Tab(filter)))
                            .flex_1()
                            .h(px(27.))
                            .rounded_md()
                            .justify_center()
                            .cursor_pointer()
                            .text_size(px(12.))
                            .text_color(rgb(if selected { WHITE } else { MUTED }))
                            .when(selected, |s| s.bg(rgb(SELECT)))
                            .hover(|s| s.bg(rgb(HOVER)))
                            .gap_1()
                            .child(title)
                            .when(filter == Filter::Running && count > 0, |el| {
                                el.child(
                                    text(count.to_string())
                                        .px_1()
                                        .rounded_sm()
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::BOLD)
                                        .bg(rgb(RUN))
                                        .text_color(rgb(INK)),
                                )
                            })
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.filter = filter;
                                app.rebuild(cx);
                            }))
                    }),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .when(!empty, |el| el.child(rows))
                    .when(empty, |el| {
                        el.child(
                            muted(if self.scanning {
                                tr("Scanning folders…")
                            } else if !self.search.read(cx).value().trim().is_empty() {
                                tr("No matching projects")
                            } else if self.filter == Filter::Active {
                                tr("Open All to star your favorite projects")
                            } else if self.filter == Filter::Running {
                                tr("Idle · No scripts running")
                            } else {
                                tr("No projects found")
                            })
                            .p_2(),
                        )
                    }),
            )
    }

    fn script_list(&self, path: &PathBuf, cx: &mut Context<Self>) -> Div {
        col()
            .size_full()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(EDGE))
            .child(
                bar()
                    .child(text(tr("Scripts")).font_weight(FontWeight::SEMIBOLD))
                    .child(muted(
                        self.scripts
                            .iter()
                            .filter(|(task, _)| *task != package::Task::Install)
                            .count()
                            .to_string(),
                    ))
                    .child(div().flex_1())
                    .child(
                        command_icon(
                            "reload",
                            "refresh-cw",
                            tr("Refresh Scripts"),
                            MUTED,
                            Command::Refresh,
                        )
                        .on_click(cx.listener(|app, _, _, cx| {
                            if let Some(path) = app.selected.clone() {
                                app.select(path, cx);
                            }
                        })),
                    ),
            )
            .child(
                col()
                    .id("scripts")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_2()
                    .gap_1()
                    .when(self.scripts.is_empty(), |el| {
                        el.child(
                            muted(if self.scripts_task.is_some() {
                                tr("Loading scripts…")
                            } else {
                                tr("No package scripts")
                            })
                            .p_2(),
                        )
                    })
                    .children(
                        self.scripts
                            .iter()
                            .enumerate()
                            .map(|(index, (name, command))| {
                                let key = Key(path.clone(), name.clone());
                                let live = self.sessions.get(&key).is_some_and(|s| s.live);
                                let failed =
                                    self.sessions.get(&key).is_some_and(|s| s.unread_failure);
                                let active = self.key().as_ref() == Some(&key);
                                let target = key.clone();
                                let definition = command.clone();
                                let run = self.run_command(&key);
                                let install = key.1 == package::Task::Install;
                                let owner = cx.weak_entity();
                                let ready =
                                    self.sessions.get(&key).is_some_and(|s| s.console.is_some());
                                let name = name.clone();
                                row()
                                    .id(("script", index))
                                    .rounded_md()
                                    .flex_shrink_0()
                                    .p_2()
                                    .cursor_pointer()
                                    .when(active, |s| s.bg(rgb(SELECT)))
                                    .when(!active, |s| s.hover(|s| s.bg(rgb(HOVER))))
                                    .child(
                                        col()
                                            .flex_1()
                                            .gap_1()
                                            .child(
                                                row()
                                                    .when(install, |r| {
                                                        r.child(icon("npm", RED).size(px(22.)))
                                                    })
                                                    .when(live, |s| s.child(dot(RUN)))
                                                    .when(failed, |s| s.child(dot(RED)))
                                                    .child(
                                                        text(name.to_string())
                                                            .font_weight(FontWeight::MEDIUM),
                                                    ),
                                            )
                                            .child(muted(command.clone())),
                                    )
                                    .child(
                                        button(
                                            ("play", index),
                                            if live { "square-terminal" } else { "play" },
                                            "",
                                            if live { RUN } else { BLUE },
                                        )
                                        .when(!live, |b| {
                                            b.tooltip(command_tip(tr("Run Script"), Command::Run))
                                        })
                                        .on_click(
                                            cx.listener(move |app, _, win, cx| {
                                                cx.stop_propagation();
                                                app.script_view();
                                                app.script = Some(key.1.clone());
                                                if !live {
                                                    app.start(key.clone(), win, cx);
                                                }
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .on_click(cx.listener(
                                        move |app, event: &ClickEvent, win, cx| {
                                            app.script_view();
                                            app.script = Some(name.clone());
                                            if event.click_count() == 2 && !live {
                                                app.execute(Command::Run, win, cx);
                                            }
                                            cx.notify();
                                        },
                                    ))
                                    .context_menu(move |menu, _, _| {
                                        let action =
                                            |title: &'static str, cmd: Command, disabled: bool| {
                                                let key = target.clone();
                                                let owner = owner.clone();
                                                PopupMenuItem::new(title)
                                                    .action(Box::new(cmd.clone()))
                                                    .disabled(disabled)
                                                    .on_click(move |_, win, cx| {
                                                        let _ = owner.update(cx, |app, cx| {
                                                            app.script_action(
                                                                key.clone(),
                                                                cmd.clone(),
                                                                win,
                                                                cx,
                                                            )
                                                        });
                                                    })
                                            };
                                        menu.item(action(tr("Run"), Command::Run, live))
                                            .item(action(
                                                tr("Restart"),
                                                Command::Restart,
                                                !live || !ready,
                                            ))
                                            .item(action(tr("Stop"), Command::Stop, !live))
                                            .separator()
                                            .item(copy_item(tr("Copy Run Command"), run.clone()))
                                            .when(!install, |menu| {
                                                menu.item(copy_item(
                                                    tr("Copy Script Definition"),
                                                    definition.clone(),
                                                ))
                                            })
                                            .separator()
                                            .item(
                                                action(
                                                    tr("Force Kill…"),
                                                    Command::Kill,
                                                    !live || !ready,
                                                )
                                                .danger(),
                                            )
                                    })
                            }),
                    ),
            )
    }

    fn terminal_surface(console: &Console, script_live: Option<bool>, cx: &App) -> Div {
        let focus = console.view.focus_handle(cx);
        let term = console.term.clone();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .on_action(move |key: &menus::ControlByte, _, cx| {
                term.update(cx, |t, _| t.input(vec![key.0]));
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .p_2()
                    .on_action(|_: &gpui_component::input::Copy, win, cx| {
                        win.dispatch_action(Box::new(boltz_terminal::Copy), cx)
                    })
                    .on_action(|_: &gpui_component::input::Paste, win, cx| {
                        win.dispatch_action(Box::new(boltz_terminal::Paste), cx)
                    })
                    .on_action(|_: &gpui_component::input::SelectAll, win, cx| {
                        win.dispatch_action(Box::new(boltz_terminal::SelectAll), cx)
                    })
                    .child(console.view.clone())
                    .context_menu(move |menu, _, _| {
                        menu.action_context(focus.clone())
                            .menu(tr("Copy"), Box::new(boltz_terminal::Copy))
                            .menu(tr("Paste"), Box::new(boltz_terminal::Paste))
                            .menu(tr("Select All"), Box::new(boltz_terminal::SelectAll))
                            .separator()
                            .menu(tr("Find…"), Box::new(Command::FindTerminal))
                            .menu(tr("Clear Terminal"), Box::new(boltz_terminal::Clear))
                            .when_some(script_live, |menu, live| {
                                menu.separator()
                                    .menu_with_disabled(
                                        tr("Restart Script"),
                                        Box::new(Command::Restart),
                                        !live,
                                    )
                                    .item(
                                        PopupMenuItem::new(tr("Force Kill…"))
                                            .danger()
                                            .disabled(!live)
                                            .action(Box::new(Command::Kill)),
                                    )
                            })
                    }),
            )
    }
    fn run_command(&self, key: &Key) -> String {
        let manager = self
            .sessions
            .get(key)
            .map(|s| s.manager)
            .or_else(|| self.script_cache.get(&key.0).map(|p| p.manager))
            .unwrap_or("npm");
        key.1.command(manager)
    }

    fn console(&self, cx: &mut Context<Self>) -> Div {
        if let Some(repo) = self.repo()
            && let Some(state) = self.repositories.get(repo).filter(|s| s.show)
        {
            return self.git_console(repo, state, cx);
        }
        let Some(key) = self.key() else {
            return col()
                .size_full()
                .items_center()
                .justify_center()
                .gap_3()
                .child(icon("folder-open", DIM).size(px(32.)))
                .child(text(tr("Choose a package with scripts")))
                .child(muted(tr("Expand a repository to see its packages.")));
        };
        let session = self.sessions.get(&key);
        let live = session.is_some_and(|s| s.live);
        let cmd = self.run_command(&key);
        let mut controls = bar()
            .child(icon("square-terminal", MUTED))
            .child(
                text(cmd.clone())
                    .flex_1()
                    .font_weight(FontWeight::MEDIUM)
                    .id("run-command")
                    .when_some(session, |el, s| {
                        el.tooltip(project_tip(s.executable.display().to_string()))
                    }),
            )
            .when(self.launching.contains(&key), |el| {
                el.child(muted(tr("Starting")))
            })
            .when_some(
                session.filter(|_| !self.launching.contains(&key)),
                |el, s| {
                    el.child(muted(tr(&s.status).to_owned()).text_color(rgb(if live {
                        RUN
                    } else {
                        MUTED
                    })))
                },
            );
        if live {
            if session.unwrap().console.is_some() {
                for (action, glyph, color, command) in [
                    ("Stop", "square", WHITE, Command::Stop),
                    ("Restart", "rotate-cw", BLUE, Command::Restart),
                ] {
                    let id = key.clone();
                    controls = controls.child(
                        command_icon(action, glyph, tr(action), color, command).on_click(
                            cx.listener(move |app, _, _, cx| app.control(id.clone(), action, cx)),
                        ),
                    );
                }
            }
        } else if session.is_some() {
            let id = key.clone();
            controls = controls.child(
                command_icon("rerun", "play", tr("Run again"), BLUE, Command::Run)
                    .on_click(cx.listener(move |app, _, win, cx| app.start(id.clone(), win, cx))),
            );
        }
        controls = controls.child(
            command_icon(
                "maximize",
                if self.panels.maximized {
                    "minimize"
                } else {
                    "maximize"
                },
                if self.panels.maximized {
                    tr("Restore Panels")
                } else {
                    tr("Maximize terminal")
                },
                MUTED,
                Command::Maximize,
            )
            .on_click(cx.listener(|app, _, win, cx| app.execute(Command::Maximize, win, cx))),
        );
        let mut panel = col().size_full().bg(rgb(INK)).child(controls);
        if let Some(console) = session.and_then(|s| s.console.as_ref()) {
            if self.finding == Some(Target::Script(key.clone())) {
                panel = panel.child(self.find_bar(console, cx));
            }
            panel = panel.child(Self::terminal_surface(console, Some(live), cx));
        } else if !live {
            let command = self
                .scripts
                .iter()
                .find(|(n, _)| n == &key.1)
                .map(|(_, cmd)| cmd.clone())
                .unwrap_or_default();
            panel = panel.child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .px_4()
                    .child(
                        row()
                            .size(px(48.))
                            .rounded_xl()
                            .bg(rgb(HEADER))
                            .justify_center()
                            .child(icon("square-terminal", BLUE).size(px(25.))),
                    )
                    .child(
                        text(cmd)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(18.)),
                    )
                    .child(muted(command))
                    .child(
                        button(
                            "run",
                            "play",
                            if key.1 == package::Task::Install {
                                tr("Install dependencies")
                            } else {
                                tr("Run Script")
                            },
                            ON_BLUE,
                        )
                        .tooltip(command_tip(tr("Run Script"), Command::Run))
                        .bg(rgb(BLUE))
                        .px_4()
                        .h(px(34.))
                        .mt_2()
                        .on_click(
                            cx.listener(move |app, _, win, cx| app.start(key.clone(), win, cx)),
                        ),
                    ),
            );
        }
        panel
    }

    fn git_bar(&self, repo: &PathBuf, compact: bool, cx: &mut Context<Self>) -> Div {
        use git::Action::*;
        let state = self.repositories.get(repo);
        let summary = state.and_then(|s| s.summary.as_ref());
        let busy = state.and_then(|s| s.busy.as_ref());
        let mut toolbar = bar().h(px(39.)).bg(rgb(PANEL)).gap_1().overflow_hidden();
        if let Some(s) = summary {
            let diverged = s.ahead > 0 && s.behind > 0;
            let counts = if s.upstream.is_some() {
                format!("↓{}  ↑{}", s.behind, s.ahead)
            } else {
                String::new()
            };
            let mut branch = format!(
                "{} · {} · {}",
                s.branch,
                s.upstream.as_deref().unwrap_or(tr("No upstream")),
                i18n::interpolate("{} behind, {} ahead", &[&s.behind, &s.ahead])
            );
            if diverged {
                branch.push_str(" · ");
                branch.push_str(tr("Diverged, fast-forward unavailable"));
            }
            toolbar = toolbar.child(
                row()
                    .id("branch")
                    .gap_1()
                    .min_w_0()
                    .flex_1()
                    .when(!compact, |el| el.child(muted(tr("Branch"))))
                    .child(
                        text(s.branch.clone())
                            .text_color(rgb(BLUE))
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .when(diverged, |el| el.child(icon("circle-alert", DIRTY)))
                    .child(muted(counts).flex_shrink_0().text_color(rgb(if diverged {
                        DIRTY
                    } else {
                        WHITE
                    })))
                    .tooltip(project_tip(branch)),
            );
            let files = i18n::interpolate(
                "{} added ({} untracked), {} modified, {} deleted · Entire repository",
                &[&s.added, &s.untracked, &s.modified, &s.deleted],
            );
            let mut lines = i18n::interpolate(
                "{} insertions, {} deletions since HEAD",
                &[&s.insertions, &s.deletions],
            );
            if s.partial {
                lines.push_str(" · ");
                lines.push_str(tr("Some new files skipped"));
            }
            toolbar = toolbar
                .child(
                    row()
                        .id("files")
                        .gap_1()
                        .px_1()
                        .child(muted(tr("Files")))
                        .child(muted(format!("+{}", s.added)).text_color(rgb(RUN)))
                        .child(muted(format!("~{}", s.modified)).text_color(rgb(DIRTY)))
                        .child(muted(format!("−{}", s.deleted)).text_color(rgb(RED)))
                        .cursor_pointer()
                        .on_click(cx.listener(|app, _, _, cx| app.switch_mode(Mode::Changes, cx)))
                        .tooltip(project_tip(files)),
                )
                .child(
                    row()
                        .id("lines")
                        .gap_1()
                        .px_1()
                        .child(muted(if s.partial { tr("Lines*") } else { tr("Lines") }))
                        .child(muted(format!("+{}", s.insertions)).text_color(rgb(RUN)))
                        .child(muted(format!("−{}", s.deletions)).text_color(rgb(RED)))
                        .tooltip(project_tip(lines)),
                );
        } else {
            let error = state.and_then(|s| s.error.clone());
            toolbar = toolbar.child(
                row()
                    .id("git-summary")
                    .flex_1()
                    .min_w_0()
                    .child(muted(if error.is_some() {
                        tr("Git unavailable")
                    } else {
                        tr("Checking Git…")
                    }))
                    .tooltip(project_tip(
                        error.unwrap_or_else(|| repo.display().to_string()),
                    )),
            );
        }
        for (action, glyph, hint, highlight) in [
            (Fetch, "refresh-cw", tr("Fetch upstream changes"), false),
            (
                Pull,
                "arrow-down",
                tr("Pull · Fast-forward only"),
                summary.is_some_and(|s| s.behind > 0),
            ),
            (
                Push,
                "arrow-up",
                tr("Push committed changes to upstream"),
                summary.is_some_and(|s| s.ahead > 0),
            ),
        ] {
            let missing = action != Fetch && summary.is_none_or(|s| s.upstream.is_none());
            let disabled = busy.is_some() || missing;
            let color = if busy == Some(&action) {
                RUN
            } else if disabled {
                DIM
            } else if highlight {
                BLUE
            } else {
                WHITE
            };
            let title = if compact { "" } else { action.label() };
            let hint = if missing {
                tr("Requires a branch with an upstream")
            } else {
                hint
            };
            toolbar = toolbar.child(
                button(action.label(), glyph, title, color)
                    .gap_1()
                    .when(disabled, |el| el.cursor_default())
                    .when(!disabled, |el| {
                        el.on_click(
                            cx.listener(move |app, _, _, cx| app.run_git(action.clone(), cx)),
                        )
                    })
                    .tooltip(project_tip(hint)),
            );
        }
        let tint = if busy.is_some() {
            RUN
        } else if state.is_some_and(|s| s.show) {
            BLUE
        } else {
            MUTED
        };
        toolbar.child(
            icon_button(
                "git-output",
                "square-terminal",
                tr("Toggle Git console"),
                tint,
            )
            .relative()
            .when(state.is_some_and(|s| s.unread_failure), |s| {
                s.child(dot(RED).absolute().top_0().right_0())
            })
            .when(busy.is_some(), |s| {
                s.child(dot(GREEN).absolute().bottom_0().right_0())
            })
            .on_click(cx.listener(|app, _, _, cx| {
                if let Some(repo) = app.repo().cloned() {
                    let state = app.repositories.entry(repo).or_default();
                    state.show = !state.show;
                    cx.notify();
                }
            })),
        )
    }

    fn git_console(
        &self,
        repo: &std::path::Path,
        state: &git_panel::Repository,
        cx: &mut Context<Self>,
    ) -> Div {
        col()
            .size_full()
            .bg(rgb(INK))
            .child(
                bar()
                    .child(icon("square-terminal", BLUE))
                    .child(
                        text(format!("Git · {}", projects::name(repo)))
                            .flex_1()
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .when_some(state.busy.as_ref(), |el, action| {
                        el.child(muted(format!("{}…", action.label())).text_color(rgb(RUN)))
                    })
                    .child(
                        icon_button("close-git", "close", tr("Close Git console"), MUTED).on_click(
                            cx.listener(|app, _, _, cx| {
                                if let Some(repo) = app.repo().cloned() {
                                    app.repositories.entry(repo).or_default().show = false;
                                }
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .id("git-log")
                    .flex_1()
                    .min_h_0()
                    .p_3()
                    .overflow_y_scroll()
                    .track_scroll(&state.scroll)
                    .text_size(px(13.))
                    .font_family(if cfg!(windows) { "Consolas" } else { "Menlo" })
                    .when(state.lines.is_empty(), |el| {
                        el.child(muted(tr("No Git operations yet.")))
                    })
                    .children(state.lines.iter().filter_map(|line| {
                        match line {
                            git::Output::Exit(code) => {
                                (!self.workspace.hide_exit_codes).then(|| {
                                    div()
                                        .text_center()
                                        .text_color(rgb(if *code == 0 { GREEN } else { RED }))
                                        .child(runner::exit_line(*code, 32))
                                })
                            }
                            git::Output::Text(line) => Some(
                                div()
                                    .text_color(rgb(if line.starts_with("$ ") {
                                        BLUE
                                    } else if line.contains("failed")
                                        || line.starts_with("fatal:")
                                        || line.starts_with("error:")
                                    {
                                        RED
                                    } else {
                                        WHITE
                                    }))
                                    .child(line.clone()),
                            ),
                        }
                    })),
            )
    }

    // Match main_content: Git output covers the current tool, and a split shows both tabs.
    fn mark_output_seen(&mut self) {
        if let Some(repo) = self.repo().cloned()
            && let Some(state) = self.repositories.get_mut(&repo)
            && state.show
        {
            state.unread_failure = false;
        } else if let Some(key) = self.key()
            && let Some(session) = self.sessions.get_mut(&key)
        {
            session.unread_failure = false;
        } else if let Some(id) = self.active_tab() {
            let pair = self
                .selected
                .as_ref()
                .and_then(|path| self.terminals.splits.get(path));
            for id in pair
                .map_or([Some(id), None], |p| [Some(p.first), Some(p.second)])
                .into_iter()
                .flatten()
            {
                if let Some(tab) = self.terminals.tabs.get_mut(&id) {
                    tab.unread_failure = false;
                }
            }
        }
    }

    fn details(&self, compact: bool, cx: &mut Context<Self>) -> Div {
        let Some(path) = &self.selected else {
            return col()
                .size_full()
                .justify_center()
                .items_center()
                .gap_3()
                .child(icon("folder-open", BLUE).size(px(36.)))
                .child(text(if self.scanning {
                    tr("Finding Git repositories…")
                } else {
                    tr("Add a folder to find projects")
                }))
                .child(
                    button("empty-add", "plus", tr("Add folder"), BLUE)
                        .tooltip(command_tip(tr("Add Project Folder"), Command::Add))
                        .on_click(cx.listener(|app, _, _, cx| app.add_folder(cx))),
                );
        };
        let active = self.workspace.active.contains(path);
        let (glyph, action) = if active {
            ("star-fill", tr("Remove from Favorites"))
        } else {
            ("star", tr("Add to Favorites"))
        };
        let project = self
            .nav
            .nodes
            .get(path)
            .map(|node| node.label.clone())
            .unwrap_or_else(|| projects::name(path));
        let folder = path.clone();
        let remotes = self
            .repo()
            .and_then(|r| self.repositories.get(r))
            .map(|r| r.remotes.clone())
            .unwrap_or_default();
        let actions = Button::new("project-actions")
            .ghost()
            .small()
            .icon(IconName::Ellipsis)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, win, cx| {
                let target = folder.clone();
                let mut menu = menu.item(
                    PopupMenuItem::new(tr(menus::OPEN_FOLDER))
                        .action(Box::new(Command::Folder))
                        .icon(IconName::FolderOpen)
                        .on_click(move |_, _, cx| cx.open_with_system(&target)),
                );
                if let Some(url) = projects::origin_github(&remotes) {
                    menu = menu.item(
                        PopupMenuItem::new(tr("Open on GitHub"))
                            .action(Box::new(Command::Github))
                            .icon(IconName::Github)
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    );
                }
                menu = menu.separator().item(
                    copy_item(tr("Copy Path"), folder.display().to_string())
                        .action(Box::new(Command::CopyPath)),
                );
                let title = tr("Copy Git Remote");
                match remotes.as_slice() {
                    [] => menu,
                    [(_, url)] => menu.item(copy_item(title, url.clone())),
                    _ => {
                        let choices = remotes.clone();
                        menu.submenu(title, win, cx, move |mut sub, _, _| {
                            for (name, url) in &choices {
                                sub = sub.item(copy_item(name.clone(), url.clone()));
                            }
                            sub
                        })
                    }
                }
            });
        let title = bar()
            .h(px(57.))
            .bg(rgb(PANEL))
            .child(
                col()
                    .flex_1()
                    .child(
                        text(project)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(16.)),
                    )
                    .child(
                        row()
                            .gap_1()
                            .child(muted(path.display().to_string()))
                            .child(actions),
                    ),
            )
            .child(
                command_icon(
                    "pin",
                    glyph,
                    action,
                    if active { BLUE } else { MUTED },
                    Command::Favorite,
                )
                .on_click(cx.listener(|app, _, _, cx| {
                    let path = app.selected.clone().unwrap();
                    app.toggle_active(path, cx);
                })),
            );
        let details = col()
            .size_full()
            .child(title)
            .when_some(self.repo(), |el, repo| {
                el.child(self.git_bar(repo, compact, cx))
            });
        let content = self.main_content(cx);
        if self.panels.maximized {
            return details.child(div().flex_1().min_h_0().child(content));
        }
        let group = h_resizable("tools-content")
            .child(
                resizable_panel()
                    .size(px(235.))
                    .size_range(px(150.)..px(450.))
                    .visible(!self.panels.hide_tools)
                    .child(self.tools_panel(path, cx)),
            )
            .child(resizable_panel().child(content));
        details.child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(self.tools_rail(cx))
                .child(div().min_w_0().flex_1().child(group)),
        )
    }
}

impl Render for Launcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(step) = self.setup {
            return self
                .setup_view(step, cx)
                .children(self.notices.overlay(window, cx));
        }
        if window.is_window_active() && !window.has_active_dialog(cx) {
            self.mark_output_seen();
        }
        if self.finding.is_some()
            && (self.finding != self.current_console() || self.find_console().is_none())
        {
            self.clear_find(cx);
        }
        self.prepare_editor(window, cx);
        self.prepare_commit(window, cx);
        self.update_menus(cx);
        let workspace = if self.panels.hide_projects || self.panels.maximized {
            self.details(false, cx).into_any_element()
        } else {
            h_resizable("workspace")
                .child(
                    resizable_panel()
                        .size(px(320.))
                        .size_range(px(272.)..px(560.))
                        .child(self.sidebar(cx)),
                )
                .child(
                    resizable_panel()
                        .child(self.details(window.viewport_size().width < px(1100.), cx)),
                )
                .into_any_element()
        };
        col()
            .size_full()
            .bg(rgb(INK))
            .text_color(rgb(WHITE))
            .text_size(px(14.))
            .when_some(self.menus.bar.clone(), |el, bar| {
                el.child(div().h(px(32.)).flex_shrink_0().bg(rgb(HEADER)).child(bar))
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(workspace)
                    .children(self.notices.overlay(window, cx)),
            )
            .child(self.status_bar(cx))
    }
}

impl Launcher {
    pub fn info(title: &'static str, lines: Vec<String>, window: &mut Window, cx: &mut App) {
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .centered()
                .w(px(530.))
                .bg(rgb(PANEL))
                .border_color(rgb(EDGE))
                .text_color(rgb(WHITE))
                .title(title)
                .child(
                    col()
                        .id("help-content")
                        .gap_2()
                        .max_h(px(300.))
                        .overflow_y_scroll()
                        .when(lines.is_empty(), |el| {
                            el.child(muted(tr("No activity yet")))
                        })
                        .children(lines.iter().map(|line| {
                            div().flex_shrink_0().text_size(px(14.)).child(line.clone())
                        })),
                )
                .footer(
                    Button::new("done")
                        .primary()
                        .label(tr("Done"))
                        .on_click(|_, win, cx| win.close_dialog(cx)),
                )
        });
    }

    fn set_language(&mut self, code: &str, win: &mut Window, cx: &mut Context<Self>) {
        self.workspace.language = code.to_owned();
        i18n::select(code);
        self.menus.invalidate();
        self.search.update(cx, |field, cx| {
            field.set_placeholder(tr("Find Project"), win, cx)
        });
        self.find.update(cx, |field, cx| {
            field.set_placeholder(tr("Find in Terminal"), win, cx)
        });
        for draft in self
            .repositories
            .values()
            .filter_map(|repo| repo.draft.as_ref())
        {
            draft.update(cx, |field, cx| {
                field.set_placeholder(tr("Commit message"), win, cx)
            });
        }
        cx.notify();
        win.refresh();
    }

    fn find_console(&self) -> Option<&Console> {
        match self.finding.as_ref()? {
            Target::Script(key) => self.sessions.get(key)?.console.as_ref(),
            Target::Tab(id) => self.terminals.tabs.get(id)?.console.as_ref(),
        }
    }
    pub fn current_console(&self) -> Option<Target> {
        if self.explorer.mode == Mode::Terminals
            && !self
                .repo()
                .and_then(|r| self.repositories.get(r))
                .is_some_and(|s| s.show)
        {
            let id = self.terminals.active(self.selected.as_ref()?)?;
            self.terminals.tabs.get(&id)?.console.as_ref()?;
            Some(Target::Tab(id))
        } else {
            let key = self.key()?;
            self.sessions.get(&key)?.console.as_ref()?;
            Some(Target::Script(key))
        }
    }

    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.current_console() else {
            return;
        };
        self.finding = Some(key);
        self.find.read(cx).focus_handle(cx).focus(window, cx);
        self.find_matches(cx);
    }

    fn clear_find(&mut self, cx: &mut Context<Self>) {
        self.find_generation += 1;
        if let Some(console) = self.find_console() {
            console.term.update(cx, |term, cx| {
                term.matches.clear();
                cx.notify();
            });
        }
        self.finding = None;
    }

    pub fn find_matches(&mut self, cx: &mut Context<Self>) {
        self.find_generation += 1;
        let version = self.find_generation;
        let Some(console) = self.find_console() else {
            return;
        };
        let query = self.find.read(cx).value();
        let term = console.term.clone();
        let pattern = format!("(?i){}", regex::escape(&query));
        let Some(search) = boltz_terminal::Search::new(&pattern).filter(|_| !query.is_empty())
        else {
            term.update(cx, |t, cx| {
                t.matches.clear();
                cx.notify();
            });
            cx.notify();
            return;
        };
        let task = term.update(cx, |t, cx| t.find_matches(search, cx));
        cx.spawn(async move |owner, cx| {
            let matches = task.await;
            let _ = owner.update(cx, |app, cx| {
                if app.find_generation != version
                    || app.find_console().is_none_or(|c| c.term != term)
                {
                    return;
                }
                app.match_index = matches.len().saturating_sub(1);
                term.update(cx, |t, cx| {
                    t.matches = matches;
                    t.activate_match(app.match_index);
                    cx.notify();
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub fn step_match(&mut self, back: bool, cx: &mut Context<Self>) {
        let Some(term) = self.find_console().map(|c| c.term.clone()) else {
            return;
        };
        let count = term.read(cx).matches.len();
        if count == 0 {
            self.find_matches(cx);
            return;
        }
        self.match_index = (self.match_index + if back { count - 1 } else { 1 }) % count;
        term.update(cx, |t, cx| {
            t.activate_match(self.match_index);
            cx.notify();
        });
        cx.notify();
    }

    fn find_bar(&self, console: &Console, cx: &mut Context<Self>) -> Div {
        let n = console.term.read(cx).matches.len();
        let focus = console.view.focus_handle(cx);
        let restore = focus.clone();
        bar()
            .capture_action(
                cx.listener(move |app, _: &gpui_component::input::Escape, win, cx| {
                    cx.stop_propagation();
                    app.clear_find(cx);
                    restore.focus(win, cx);
                    cx.notify();
                }),
            )
            .bg(rgb(HEADER))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(Input::new(&self.find).small().cleanable(true)),
            )
            .child(muted(if n > 0 {
                format!("{} / {n}", self.match_index + 1)
            } else {
                "0 / 0".into()
            }))
            .child(
                button("prev", "chevron-up", "", WHITE)
                    .tooltip(key_tip(tr("Previous match"), "shift-enter"))
                    .on_click(cx.listener(|app, _, _, cx| app.step_match(true, cx))),
            )
            .child(
                button("next", "chevron-down", "", WHITE)
                    .tooltip(key_tip(tr("Next match"), "enter"))
                    .on_click(cx.listener(|app, _, _, cx| app.step_match(false, cx))),
            )
            .child(
                button("close-find", "close", "", MUTED)
                    .tooltip(key_tip(tr("Close search"), "escape"))
                    .on_click(cx.listener(move |app, _, win, cx| {
                        app.clear_find(cx);
                        focus.focus(win, cx);
                        cx.notify();
                    })),
            )
    }
}

impl Launcher {
    pub(super) fn open_quit_dialog(
        launcher: Entity<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> DialogId {
        use gpui_component::{ActiveTheme, scroll::ScrollableElement};

        let cancel = cx.focus_handle();
        let initial_focus = cancel.clone();
        let id = window.open_dialog(cx, move |dialog, _, cx| {
            let keys = launcher.read(cx).running_keys();
            let unsaved = launcher.read(cx).explorer.unsaved();
            let dirty = !unsaved.is_empty();
            let shells = launcher.read(cx).terminals.quit_summary();
            let mono = cx.theme().mono_font_family.clone();
            let single = keys.len() == 1;
            let count = format!("{} ({})", tr("Running Scripts"), keys.len());
            let list = col()
                .h(px(164.))
                .flex_shrink_0()
                .rounded_md()
                .border_1()
                .border_color(rgb(EDGE))
                .bg(rgb(INK))
                .overflow_y_scrollbar()
                .children(keys.iter().enumerate().map(|(i, key)| {
                    let path = key.0.display().to_string();
                    let command = launcher.read(cx).run_command(key);
                    col()
                        .id(("quit-script", i))
                        .h(px(54.))
                        .flex_shrink_0()
                        .justify_center()
                        .gap_1()
                        .pl_3()
                        .pr_5()
                        .when(i > 0, |row| row.border_t_1().border_color(rgb(EDGE)))
                        .tooltip(project_tip(format!("{path} · {command}")))
                        .child(
                            row()
                                .justify_between()
                                .child(text(projects::name(&key.0)).font_weight(FontWeight::MEDIUM))
                                .child(
                                    muted(command)
                                        .text_color(rgb(RUN))
                                        .font_family(mono.clone()),
                                ),
                        )
                        .child(muted(path).font_family(mono.clone()))
                }));
            let warning = tr("Quitting immediately stops scripts and their child processes.");
            let dismiss = launcher.clone();
            let close = launcher.clone();
            let confirm = launcher.clone();
            let footer = row()
                .px_5()
                .justify_end()
                .child(
                    Button::new("cancel-quit")
                        .track_focus(&cancel)
                        .label(tr("Cancel"))
                        .on_click(move |_, window, cx| {
                            dismiss.update(cx, |app, cx| app.dismiss_quit_dialog(window, cx))
                        }),
                )
                .child(
                    Button::new("kill-and-quit")
                        .danger()
                        .label(if !shells.is_empty() {
                            tr("Close All & Quit")
                        } else if dirty && keys.is_empty() {
                            tr("Discard & Quit")
                        } else if dirty {
                            tr("Discard, Kill & Quit")
                        } else if single {
                            tr("Kill Script & Quit")
                        } else {
                            tr("Kill All & Quit")
                        })
                        .on_click(move |_, window, cx| {
                            confirm.update(cx, |app, cx| app.kill_and_quit(window, cx))
                        }),
                );
            dialog
                .centered()
                .w(px(500.))
                .p_0()
                .pb(px(18.))
                .gap(px(18.))
                .rounded_lg()
                .bg(rgb(PANEL))
                .border_color(rgb(EDGE))
                .text_color(rgb(WHITE))
                .text_size(px(13.))
                .close_button(false)
                .overlay_closable(false)
                .on_close(move |_, _, cx| close.update(cx, |app, _| app.quit_dialog = None))
                .title(
                    bar()
                        .h(px(52.))
                        .px_5()
                        .bg(rgb(HEADER))
                        .rounded_t_lg()
                        .child(icon("triangle-alert", DIRTY).size(px(19.)))
                        .child(
                            text(tr("Quit Multi-Launcher?"))
                                .text_size(px(17.))
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                )
                .child(
                    col()
                        .px_5()
                        .pt_2()
                        .gap_3()
                        .flex_shrink_0()
                        .when(dirty, |s| {
                            s.child(div().text_color(rgb(DIRTY)).child(i18n::interpolate(
                                "Unsaved edits will be discarded. Files affected: {}",
                                &[&unsaved.len()],
                            )))
                            .child(
                                col()
                                    .id("unsaved-files")
                                    .max_h(px(94.))
                                    .overflow_y_scroll()
                                    .children(unsaved.into_iter().map(|name| div().child(name))),
                            )
                        })
                        .when(!shells.is_empty(), |el| {
                            el.child(div().text_color(rgb(DIRTY)).child(shells))
                        })
                        .when(!keys.is_empty(), |s| {
                            s.child(text(count).font_weight(FontWeight::MEDIUM))
                                .child(list)
                                .child(div().text_color(rgb(DIRTY)).child(warning))
                        }),
                )
                .footer(footer)
        });
        initial_focus.focus(window, cx);
        id
    }
}
