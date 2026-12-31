use super::*;
use gpui_component::{WindowExt, input, menu::AppMenuBar};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Action)]
#[action(no_json)]
pub(crate) enum Command {
    About,
    Updates,
    Settings,
    Hide,
    HideOthers,
    ShowAll,
    Quit,
    Add,
    Folders,
    Scan,
    Close,
    FindProject,
    FindTerminal,
    NewShell,
    RenameShell,
    ShowShells,
    Tab(Filter),
    Tree(bool),
    Projects,
    Tools,
    SaveFile,
    Maximize,
    Zoom(i8),
    FullScreen,
    Favorite,
    Folder,
    Editor,
    Terminal,
    CopyPath,
    CopyRepo,
    Github,
    CopyUrl,
    Refresh,
    Run,
    Restart,
    Stop,
    Jump(Key),
    StopAll,
    Kill,
    Minimize,
    ZoomWindow,
    Front,
    Help,
    Setup,
    Shortcuts,
    Repository,
    Issue,
    Logs,
}
use Command::*;

#[derive(Clone, Debug, PartialEq, Action)]
#[action(no_json)]
struct Unavailable;

const SHORTCUTS: &[(&str, Command, &str)] = &[
    (",", Settings, "Settings"),
    ("o", Add, "Add Project Folder"),
    ("shift-o", Folders, "Manage Project Folders"),
    ("shift-r", Scan, "Rescan Projects"),
    ("w", Close, "Close Window"),
    ("p", FindProject, "Find Project"),
    ("`", ShowShells, "Terminals"),
    ("shift-`", NewShell, "New Terminal"),
    ("f", FindTerminal, "Find in Terminal"),
    ("1", Tab(Filter::Active), "Favorites"),
    ("2", Tab(Filter::Running), "Running"),
    ("3", Tab(Filter::All), "All Projects"),
    ("b", Projects, "Show Projects Sidebar"),
    ("shift-b", Tools, "Show Tools Sidebar"),
    ("s", SaveFile, "Save File"),
    ("j", Maximize, "Maximize Content"),
    ("=", Zoom(1), "Zoom In"),
    ("-", Zoom(-1), "Zoom Out"),
    ("0", Zoom(0), "Actual Size"),
    ("d", Favorite, "Add to Favorites"),
    ("shift-f", Folder, "Open Folder"),
    ("r", Refresh, "Refresh Scripts"),
    ("enter", Run, "Run Script"),
    ("shift-enter", Restart, "Restart Script"),
    (".", Stop, "Stop Script"),
    ("shift-.", StopAll, "Stop All Scripts"),
    ("alt-.", Kill, "Force Kill Script"),
    #[cfg(target_os = "macos")]
    ("q", Quit, "Exit"),
    #[cfg(target_os = "macos")]
    ("h", Hide, "Hide Multi-Launcher"),
    #[cfg(target_os = "macos")]
    ("alt-h", HideOthers, "Hide Others"),
    #[cfg(target_os = "macos")]
    ("m", Minimize, "Minimize"),
    #[cfg(target_os = "macos")]
    ("ctrl-f", FullScreen, "Toggle Full Screen"),
];

fn shortcut(key: &str) -> String {
    format!(
        "{}-{key}",
        if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        }
    )
}

#[derive(Clone, Debug, PartialEq, Action)]
#[action(no_json)]
pub struct ControlByte(pub u8);

pub fn install(view: &Entity<Launcher>, window: &Window, cx: &mut App) {
    let bindings = SHORTCUTS
        .iter()
        .map(|(key, action, _)| {
            KeyBinding::load(
                &shortcut(key),
                Box::new(action.clone()),
                None,
                false,
                None,
                cx,
            )
            .expect("valid menu shortcut")
        })
        .collect::<Vec<_>>();
    cx.bind_keys(bindings);
    cx.bind_keys([KeyBinding::new("f2", RenameShell, Some("Terminal"))]);
    #[cfg(not(target_os = "macos"))]
    {
        // Preserve readline and tmux even when application or widget shortcuts overlap.
        let terminal = std::rc::Rc::new(KeyBindingContextPredicate::parse("Terminal").unwrap());
        let controls = "abcdkoprsw"
            .bytes()
            .map(|b| {
                KeyBinding::load(
                    &format!("ctrl-{}", b as char),
                    Box::new(ControlByte(b - b'a' + 1)),
                    Some(terminal.clone()),
                    false,
                    None,
                    cx,
                )
                .expect("valid terminal shortcut")
            })
            .collect::<Vec<_>>();
        cx.bind_keys(controls);
        cx.bind_keys([
            KeyBinding::new("ctrl-shift-c", boltz_terminal::Copy, Some("Terminal")),
            KeyBinding::new("ctrl-shift-v", boltz_terminal::Paste, Some("Terminal")),
        ]);
    }
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([KeyBinding::new("ctrl-shift-z", input::Redo, Some("Input"))]);
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([KeyBinding::new("f11", FullScreen, None)]);
    let owner = view.downgrade();
    let handle = window.window_handle();
    cx.on_action(move |cmd: &Command, cx| {
        let cmd = cmd.clone();
        let owner = owner.clone();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                if window.has_active_dialog(cx)
                    && !matches!(cmd, Quit | Hide | HideOthers | ShowAll | Minimize)
                {
                    if cmd == Close {
                        let _ = owner.update(cx, |app, _| app.quit_dialog = None);
                        window.close_dialog(cx);
                    }
                    return;
                }
                let _ = owner.update(cx, |app, cx| app.execute(cmd, window, cx));
            });
        });
    });
}

#[derive(Default, Clone, Copy, PartialEq)]
pub struct Panels {
    pub hide_projects: bool,
    pub hide_tools: bool,
    pub maximized: bool,
}

#[derive(PartialEq)]
struct Snapshot {
    panels: Panels,
    filter: Filter,
    tree: bool,
    scanning: bool,
    project: bool,
    favorite: bool,
    github: bool,
    file_open: bool,
    script: bool,
    live: bool,
    console: bool,
    running: Vec<Key>,
}

pub struct MenuState {
    last: Option<Snapshot>,
    pub bar: Option<Entity<AppMenuBar>>,
}

impl MenuState {
    pub fn invalidate(&mut self) {
        self.last = None;
    }

    pub fn new(cx: &mut App) -> Self {
        Self {
            last: None,
            bar: (!cfg!(target_os = "macos")).then(|| AppMenuBar::new(cx)),
        }
    }
}

fn item(name: impl Into<SharedString>, action: Command, enabled: bool) -> MenuItem {
    MenuItem::action(name, action).disabled(!enabled)
}

// Used when a menu cannot resolve the action through its own focus path.
pub fn shortcut_label(title: &str, action: &dyn Action, cx: &App) -> String {
    let map = cx.key_bindings();
    let map = map.borrow();
    let Some(key) = map
        .bindings_for_action(action)
        .next_back()
        .and_then(|b| b.keystrokes().first())
    else {
        return title.to_owned();
    };
    let keys = gpui_component::kbd::Kbd::format(&Keystroke {
        modifiers: *key.modifiers(),
        key: key.key().to_owned(),
        key_char: None,
    });
    format!("{title}    {keys}")
}

pub const OPEN_FOLDER: &str = if cfg!(target_os = "macos") {
    "Open in Finder"
} else if cfg!(windows) {
    "Open in File Explorer"
} else {
    "Open Folder"
};

impl Snapshot {
    fn build(&self) -> Vec<Menu> {
        let sep = MenuItem::separator;
        let mac = cfg!(target_os = "macos");
        let mut menus = Vec::new();
        if mac {
            menus.push(Menu::new("Multi-Launcher").items([
                MenuItem::action(tr("About Multi-Launcher"), About),
                sep(),
                MenuItem::action(tr("Settings…"), Settings),
                sep(),
                MenuItem::action(tr("Hide Multi-Launcher"), Hide),
                MenuItem::action(tr("Hide Others"), HideOthers),
                MenuItem::action(tr("Show All"), ShowAll),
                sep(),
                MenuItem::action(tr("Quit Multi-Launcher"), Quit),
            ]));
        }
        let mut file = vec![
            MenuItem::action(tr("Add Project Folder…"), Add),
            MenuItem::action(tr("Manage Project Folders…"), Folders),
            sep(),
            item(tr("Rescan Projects"), Scan, !self.scanning),
            item(tr("Save File"), SaveFile, self.file_open),
            sep(),
        ];
        if mac {
            file.push(MenuItem::action(tr("Close Window"), Close));
        } else {
            file.extend([
                MenuItem::action(tr("Settings…"), Settings),
                sep(),
                MenuItem::action(tr("Exit"), Quit),
            ]);
        }
        menus.push(Menu::new(tr("File")).items(file));
        menus.push(Menu::new(tr("Edit")).items([
            MenuItem::action(tr("Undo"), input::Undo),
            MenuItem::action(tr("Redo"), input::Redo),
            sep(),
            MenuItem::action(tr("Cut"), input::Cut),
            MenuItem::action(tr("Copy"), input::Copy),
            MenuItem::action(tr("Paste"), input::Paste),
            MenuItem::action(tr("Select All"), input::SelectAll),
            sep(),
            MenuItem::action(tr("Find Project…"), FindProject),
            item(tr("Find in Terminal…"), FindTerminal, self.console),
        ]));
        let p = self.panels;
        menus.push(
            Menu::new(tr("View")).items([
                item(tr("Terminals"), ShowShells, self.project),
                item(tr("New Terminal"), NewShell, self.project),
                sep(),
                MenuItem::action(tr("Favorites"), Tab(Filter::Active))
                    .checked(self.filter == Filter::Active),
                MenuItem::action(tr("Running Projects"), Tab(Filter::Running))
                    .checked(self.filter == Filter::Running),
                MenuItem::action(tr("All Projects"), Tab(Filter::All))
                    .checked(self.filter == Filter::All),
                sep(),
                MenuItem::action(tr("Flat List"), Tree(false)).checked(!self.tree),
                MenuItem::action(tr("Tree"), Tree(true)).checked(self.tree),
                sep(),
                MenuItem::action(tr("Show Projects Sidebar"), Projects)
                    .checked(!p.hide_projects && !p.maximized),
                MenuItem::action(tr("Show Tools Sidebar"), Tools)
                    .checked(!p.hide_tools && !p.maximized),
                MenuItem::action(
                    if p.maximized {
                        tr("Restore Panels")
                    } else {
                        tr("Maximize Content")
                    },
                    Maximize,
                ),
                sep(),
                MenuItem::action(tr("Zoom In"), Zoom(1)),
                MenuItem::action(tr("Zoom Out"), Zoom(-1)),
                MenuItem::action(tr("Actual Size"), Zoom(0)),
                sep(),
                MenuItem::action(tr("Toggle Full Screen"), FullScreen),
            ]),
        );
        menus.push(Menu::new(tr("Project")).items([
            item(
                if self.favorite {
                    tr("Remove from Favorites")
                } else {
                    tr("Add to Favorites")
                },
                Favorite,
                self.project,
            ),
            sep(),
            item(tr(OPEN_FOLDER), Folder, self.project),
            item(tr("Open in Terminal"), Terminal, self.project),
            item(tr("Open in Editor"), Editor, self.project),
            sep(),
            item(tr("Copy Project Path"), CopyPath, self.project),
            item(tr("Copy Repository Path"), CopyRepo, self.project),
            sep(),
            item(tr("Open on GitHub"), Github, self.github),
            item(tr("Copy GitHub URL"), CopyUrl, self.github),
            sep(),
            item(tr("Refresh Scripts"), Refresh, self.project),
        ]));
        let mut running = Vec::new();
        for key in &self.running {
            let name = projects::name(&key.0);
            let duplicate = self
                .running
                .iter()
                .any(|k| k.0 != key.0 && projects::name(&k.0) == name && k.1 == key.1);
            let label = if duplicate {
                key.0.display().to_string()
            } else {
                name
            };
            running.push(MenuItem::action(
                format!("{label} / {}", key.1),
                Jump(key.clone()),
            ));
        }
        if !running.is_empty() {
            running.push(sep());
        }
        running.push(MenuItem::action(
            tr("Show All Running"),
            Tab(Filter::Running),
        ));
        menus.push(
            Menu::new(tr("Run")).items([
                item(tr("Run Script"), Run, self.script && !self.live),
                item(tr("Restart Script"), Restart, self.live && self.console),
                item(tr("Stop Script"), Stop, self.live),
                sep(),
                MenuItem::submenu(
                    Menu::new(format!(
                        "{} ({})",
                        tr("Running Scripts"),
                        self.running.len()
                    ))
                    .items(running),
                ),
                item(tr("Stop All Scripts…"), StopAll, !self.running.is_empty()),
                sep(),
                item(tr("Force Kill Script…"), Kill, self.live && self.console),
            ]),
        );
        if mac {
            menus.push(Menu::new(tr("Window")).items([
                MenuItem::action(tr("Minimize"), Minimize),
                MenuItem::action(tr("Zoom"), ZoomWindow),
                sep(),
                MenuItem::action(tr("Bring All to Front"), Front),
            ]));
        }
        let mut help = vec![
            MenuItem::action(tr("Multi-Launcher Help"), Help),
            MenuItem::action(tr("Setup Wizard…"), Setup),
            MenuItem::action(tr("Keyboard Shortcuts"), Shortcuts),
            sep(),
            MenuItem::action(tr("Check for Updates…"), Updates),
            MenuItem::action(tr("Open GitHub Repository"), Repository),
            MenuItem::action(tr("Report an Issue…"), Issue),
            sep(),
            MenuItem::action(tr("Show Logs"), Logs),
        ];
        if !mac {
            help.extend([sep(), MenuItem::action(tr("About Multi-Launcher"), About)]);
        }
        menus.push(Menu::new(tr("Help")).items(help));
        menus
    }
}

impl Launcher {
    pub(super) fn running_keys(&self) -> Vec<Key> {
        let mut keys = self
            .sessions
            .iter()
            .filter(|(_, s)| s.live)
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>();
        keys.sort();
        keys
    }

    pub fn update_menus(&mut self, cx: &mut Context<Self>) {
        let repo = self
            .selected
            .as_ref()
            .and_then(|path| self.nav.nodes.get(path)?.repo.as_ref());
        let session = self.key().and_then(|key| self.sessions.get(&key));
        let state = Snapshot {
            panels: self.panels,
            filter: self.filter,
            tree: self.tree_tabs.contains(&self.filter),
            scanning: self.scanning,
            project: repo.is_some(),
            favorite: self
                .selected
                .as_ref()
                .is_some_and(|p| self.workspace.active.contains(p)),
            github: repo.is_some_and(|r| self.github.contains_key(r)),
            file_open: self.explorer.mode == Mode::Files
                && self
                    .file_path()
                    .is_some_and(|path| self.explorer.documents.contains_key(&path))
                && !repo
                    .and_then(|r| self.repositories.get(r))
                    .is_some_and(|r| r.show),
            script: self.key().is_some(),
            live: session.is_some_and(|s| s.live),
            console: self.current_console().is_some(),
            running: self.running_keys(),
        };
        if self.menus.last.as_ref() == Some(&state) {
            return;
        }
        let menus = state.build();
        self.menus.last = Some(state);
        if let Some(bar) = &self.menus.bar {
            gpui_component::GlobalState::global_mut(cx)
                .set_app_menus(menus.into_iter().map(Menu::owned).collect());
            bar.update(cx, |bar, cx| bar.reload(cx));
        } else {
            // AppKit validates by action type even for disabled items. Preserve
            // the hint before substituting an action with no handler.
            let mut menus = menus;
            for item in menus.iter_mut().flat_map(|menu| &mut menu.items) {
                if let MenuItem::Action {
                    name,
                    action,
                    disabled: true,
                    ..
                } = item
                {
                    *name = shortcut_label(name, action.as_ref(), cx).into();
                    *action = Box::new(Unavailable);
                }
            }
            cx.set_menus(menus);
        }
    }

    pub fn record(&mut self, line: String) {
        if self.log.len() >= 100 {
            self.log.pop_front();
        }
        self.log.push_back(line);
    }

    pub fn execute(&mut self, cmd: Command, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup.is_some()
            && !matches!(
                cmd,
                Quit | Close | Hide | HideOthers | ShowAll | Minimize | FullScreen
            )
        {
            return;
        }
        const REPO: &str = "https://github.com/atheros/multi-launcher";
        match cmd {
            Hide => cx.hide(),
            HideOthers => cx.hide_other_apps(),
            ShowAll => cx.unhide_other_apps(),
            Quit | Close => {
                if cmd == Quit {
                    window.activate_window();
                }
                if self.can_close(window, cx) {
                    window.remove_window();
                }
            }
            Minimize => window.minimize_window(),
            ZoomWindow => window.zoom_window(),
            Front => window.activate_window(),
            FullScreen => window.toggle_fullscreen(),
            Add => self.add_folder(cx),
            Folders => Self::open_folders(cx.entity(), window, cx),
            Scan => {
                if !self.scanning {
                    self.scan(cx)
                }
            }
            FindProject => {
                self.panels.maximized = false;
                self.panels.hide_projects = false;
                self.search.read(cx).focus_handle(cx).focus(window, cx);
            }
            RenameShell => {
                if let Some(id) = self.active_tab() {
                    self.rename_tab(id, window, cx);
                }
            }
            NewShell => self.new_shell(None, window, cx),
            ShowShells => {
                self.panels.maximized = false;
                self.switch_mode(Mode::Terminals, cx);
            }
            FindTerminal => self.open_find(window, cx),
            Tab(filter) => {
                self.panels.maximized = false;
                self.panels.hide_projects = false;
                self.filter = filter;
                self.rebuild(cx);
            }
            Tree(tree) => {
                if tree {
                    self.tree_tabs.insert(self.filter);
                } else {
                    self.tree_tabs.remove(&self.filter);
                }
                self.rebuild(cx);
            }
            SaveFile => self.save_document(cx),
            Projects | Tools => {
                let hidden = if cmd == Projects {
                    &mut self.panels.hide_projects
                } else {
                    &mut self.panels.hide_tools
                };
                *hidden = !self.panels.maximized && !*hidden;
                self.panels.maximized = false;
            }
            Maximize => self.panels.maximized = !self.panels.maximized,
            Zoom(delta) => {
                let size = if delta == 0 {
                    self.workspace.font_size.unwrap_or(14)
                } else {
                    (f32::from(boltz_terminal::TerminalSettings::get_global(cx).font_size) as u8)
                        .saturating_add_signed(delta)
                };
                ui::set_font(size, cx);
                window.refresh();
            }
            Favorite | Folder | Terminal | Editor | CopyPath | CopyRepo | Github | CopyUrl
            | Refresh => {
                let Some(path) = self.selected.clone() else {
                    return;
                };
                let Some(repo) = self
                    .nav
                    .nodes
                    .get(&path)
                    .and_then(|node| node.repo.as_ref())
                else {
                    return;
                };
                match cmd {
                    Favorite => self.toggle_active(path, cx),
                    Folder => cx.open_with_system(&path),
                    Terminal | Editor => self.open_tool(&path, cmd == Editor),
                    CopyPath | CopyRepo => {
                        let target = if cmd == CopyPath { &path } else { repo };
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            target.display().to_string(),
                        ));
                    }
                    Github | CopyUrl => {
                        if let Some(url) = self.github.get(repo) {
                            if cmd == Github {
                                cx.open_url(url);
                            } else {
                                cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                            }
                        }
                    }
                    Refresh => {
                        self.notice.clear();
                        self.select(path, cx);
                    }
                    _ => unreachable!(),
                }
            }
            Run | Restart | Stop | Kill => {
                if let Some(key) = self.key() {
                    self.script_action(key, cmd, window, cx)
                }
            }
            StopAll => self.confirm_stop(self.running_keys(), false, window, cx),
            Jump(key) => {
                if !self.sessions.get(&key).is_some_and(|s| s.live) {
                    return;
                }
                self.search.update(cx, |s, cx| s.set_value("", window, cx));
                self.filter = Filter::Running;
                self.select(key.0.clone(), cx);
                self.script_view();
                self.script = Some(key.1.clone());
                self.rebuild(cx);
                if let Some(c) = self.sessions[&key].console.as_ref() {
                    window.focus(&c.view.focus_handle(cx), cx);
                }
            }
            Settings => self.settings(window, cx),
            Updates => Self::check_updates(window, cx),
            Setup => self.setup = Some(ui::Step::Welcome),
            About => Self::info(
                tr("About Multi-Launcher"),
                vec![
                    format!("Multi-Launcher {}", env!("CARGO_PKG_VERSION")),
                    tr("Run npm scripts across Git repositories.").into(),
                ],
                window,
                cx,
            ),
            Help => Self::info(
                tr("Multi-Launcher Help"),
                vec![
                    tr("Add a project folder from File to scan for Git repositories.").into(),
                    tr("Choose All and star a project to keep it in Favorites.").into(),
                    tr("Select a script to inspect it. Run only scripts you trust.").into(),
                    tr("Use Run → Running Scripts to switch between terminals.").into(),
                    tr("Stop sends Ctrl+C. Restart and Force Kill terminate the process tree.")
                        .into(),
                    tr("Closing the window ends managed scripts.").into(),
                ],
                window,
                cx,
            ),
            Shortcuts => Self::info(
                tr("Keyboard Shortcuts"),
                SHORTCUTS
                    .iter()
                    .map(|(_, action, title)| shortcut_label(tr(title), action, cx))
                    .chain(std::iter::once(shortcut_label(
                        tr("Rename terminal"),
                        &RenameShell,
                        cx,
                    )))
                    .chain(
                        (!cfg!(target_os = "macos"))
                            .then(|| shortcut_label(tr("Toggle Full Screen"), &FullScreen, cx)),
                    )
                    .collect(),
                window,
                cx,
            ),
            Repository => cx.open_url(REPO),
            Issue => cx.open_url(&format!("{REPO}/issues/new")),
            Logs => Self::info(
                tr("Session Logs"),
                self.log.iter().rev().cloned().collect(),
                window,
                cx,
            ),
        }
        cx.notify();
    }

    pub fn open_tool(&mut self, path: &Path, editor: bool) {
        use std::process::Command;
        let mut command = if editor {
            let exe = self.workspace.editor.trim();
            let mut cmd = Command::new(if exe.is_empty() { "code" } else { exe });
            cmd.arg(path);
            cmd
        } else {
            #[cfg(target_os = "macos")]
            let cmd = {
                let mut cmd = Command::new("open");
                cmd.args(["-a", "Terminal"]).arg(path);
                cmd
            };
            #[cfg(windows)]
            let cmd = {
                let mut cmd = Command::new("wt.exe");
                cmd.arg("-d").arg(path);
                cmd
            };
            #[cfg(not(any(windows, target_os = "macos")))]
            let cmd = {
                let mut cmd = Command::new("x-terminal-emulator");
                cmd.current_dir(path);
                cmd
            };
            cmd
        };
        match command.spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
            Err(err) => {
                self.notice = format!(
                    "{} · {err}",
                    if editor {
                        tr("Could not open editor. Check Settings.")
                    } else {
                        tr("Could not open terminal")
                    }
                )
            }
        }
    }

    pub fn script_action(
        &mut self,
        key: Key,
        cmd: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match cmd {
            Run => {
                self.script_view();
                self.script = Some(key.1.clone());
                self.start(key, window, cx);
            }
            Restart => self.control(key, "Restart", cx),
            Stop => self.control(key, "Stop", cx),
            Kill => {
                if self
                    .sessions
                    .get(&key)
                    .is_some_and(|s| s.live && s.console.is_some())
                {
                    self.confirm_stop(vec![key], true, window, cx);
                }
            }
            _ => unreachable!(),
        }
    }

    fn confirm_stop(
        &self,
        keys: Vec<Key>,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if keys.is_empty() {
            return;
        }
        let owner = cx.weak_entity();
        let title = if force {
            format!(
                "{} · {} / {}?",
                tr("Force Kill"),
                projects::name(&keys[0].0),
                keys[0].1
            )
        } else {
            format!("{} ({})?", tr("Stop All Scripts"), keys.len())
        };
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let owner = owner.clone();
            let keys = keys.clone();
            dialog
                .confirm()
                .title(title.clone())
                .description(if force {
                    tr("The process tree will be terminated immediately.")
                } else {
                    tr("Send Ctrl+C to each running script.")
                })
                .ok_text(if force {
                    tr("Force Kill")
                } else {
                    tr("Stop All")
                })
                .on_ok(move |_, _, cx| {
                    let _ = owner.update(cx, |app, cx| {
                        for key in &keys {
                            app.control(key.clone(), if force { "Kill" } else { "Stop" }, cx)
                        }
                    });
                    true
                })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Filter, Jump, Key, MenuItem, Panels, Setup, Snapshot, Updates};

    fn idle_snapshot() -> Snapshot {
        Snapshot {
            panels: Panels::default(),
            filter: Filter::All,
            tree: true,
            scanning: false,
            project: true,
            favorite: false,
            github: false,
            file_open: false,
            script: true,
            live: false,
            console: false,
            running: vec![],
        }
    }

    #[test]
    fn save_is_available_as_soon_as_a_file_is_open() {
        let mut state = idle_snapshot();
        for open in [false, true] {
            state.file_open = open;
            let file = state
                .build()
                .into_iter()
                .find(|m| m.name == "File")
                .unwrap();
            let save = file
                .items
                .iter()
                .find(|item| {
                    matches!(item,
                        MenuItem::Action { name, .. } if name == "Save File"
                    )
                })
                .unwrap();
            assert_eq!(save.is_disabled(), !open);
        }
    }

    #[test]
    fn help_menu_exposes_setup_and_updates() {
        let help = idle_snapshot()
            .build()
            .into_iter()
            .find(|m| m.name == "Help")
            .unwrap();
        for expected in [Setup, Updates] {
            assert!(help.items.iter().any(|item| matches!(item,
                MenuItem::Action { action, .. } if action.partial_eq(&expected) && !item.is_disabled()
            )));
        }
    }

    #[test]
    fn run_menu_tracks_selected_script_and_other_sessions() {
        let mut state = idle_snapshot();
        let run = |state: &Snapshot| {
            state
                .build()
                .into_iter()
                .find(|menu| menu.name == "Run")
                .unwrap()
        };
        let idle = run(&state);
        assert!(!idle.items[0].is_disabled());
        assert!(idle.items[2].is_disabled() && idle.items[5].is_disabled());
        for path in ["one/site", "two/site"] {
            state
                .running
                .push(Key(path.into(), crate::package::Task::Script("dev".into())));
        }
        let other = run(&state);
        assert!(!other.items[0].is_disabled() && !other.items[5].is_disabled());
        state.live = true;
        state.console = true;
        let active = run(&state);
        assert!(active.items[0].is_disabled());
        assert!(
            matches!(&active.items[0], MenuItem::Action { action, .. } if action.partial_eq(&super::Run))
        );
        assert!(!active.items[1].is_disabled() && !active.items[2].is_disabled());
        let MenuItem::Submenu(list) = &active.items[4] else {
            panic!("missing sessions")
        };
        for (i, key) in state.running.iter().enumerate() {
            let MenuItem::Action { name, action, .. } = &list.items[i] else {
                panic!("missing jump")
            };
            assert_eq!(name.as_ref(), format!("{} / dev", key.0.display()));
            assert!(action.partial_eq(&Jump(key.clone())));
        }
    }
}
