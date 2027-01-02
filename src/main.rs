mod assets;
mod environment;
mod explorer;
use explorer::{Explorer, Mode};
mod git;
mod git_panel;
mod i18n;
use i18n::tr;
mod menus;
mod navigation;
mod package;
mod profile_edit;
mod profiles;
mod project_config;
mod projects;
mod runner;
mod shortcuts;
mod terminals;
mod ui;
mod updates;
use gpui::{prelude::*, *};
use gpui_component::{
    Root, Theme, ThemeMode, WindowExt,
    dialog::DialogId,
    input::{InputEvent, InputState},
    tree::{TreeEvent, TreeItem, TreeState},
};
use projects::{Project, Workspace};
use runner::{Console, Key};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Filter {
    Active,
    Running,
    All,
}

struct Session {
    console: Option<Console>,
    status: String,
    live: bool,
    unread_failure: bool,
    restart: bool,
    command: String,
    manager: &'static str,
    executable: PathBuf,
}

fn run_failed(status: &str, success: Option<bool>) -> bool {
    success == Some(false) && !matches!(status, "Stopping" | "Killing" | "Restarting")
}

#[cfg(test)]
mod tests {
    use super::run_failed;
    #[test]
    fn only_unexpected_failures_need_attention() {
        assert!(run_failed("Running", Some(false)));
        assert!(!run_failed("Running", Some(true)));
        assert!(!run_failed("Running", None));
        for action in ["Stopping", "Killing", "Restarting"] {
            assert!(!run_failed(action, Some(false)));
        }
    }
}

struct Launcher {
    setup: Option<ui::Step>,
    menus: menus::MenuState,
    panels: menus::Panels,
    explorer: Explorer,
    find: Entity<InputState>,
    terminals: terminals::Terminals,
    finding: Option<terminals::Target>,
    match_index: usize,
    find_generation: u64,
    log: std::collections::VecDeque<String>,
    workspace: Workspace,
    resolver: std::sync::Arc<environment::Resolver>,
    projects: Vec<Project>,
    git: HashMap<PathBuf, Option<bool>>,
    repositories: HashMap<PathBuf, git_panel::Repository>,
    detail_task: Option<Task<()>>,
    scripts_task: Option<Task<()>>,
    script_cache: HashMap<PathBuf, package::Package>,
    launching: HashSet<Key>,
    github: HashMap<PathBuf, String>,
    nav: navigation::Navigation,
    tree: Entity<TreeState>,
    search: Entity<InputState>,
    filter: Filter,
    tree_tabs: HashSet<Filter>,
    expanded: HashSet<PathBuf>,
    selected: Option<PathBuf>,
    scripts: Vec<(package::Task, String)>,
    script: Option<package::Task>,
    sessions: HashMap<Key, Session>,
    quit_dialog: Option<DialogId>,
    installing_update: bool,
    quitting: bool,
    finished: std::collections::VecDeque<Key>,
    scanning: bool,
    notices: ui::Notices,
    generation: u64,
}

impl Launcher {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let workspace = Workspace::load();
        ui::set_theme(workspace.theme, window, cx);
        cx.observe_window_activation(window, |_, _, cx| cx.notify())
            .detach();
        cx.observe_window_appearance(window, |app, window, cx| {
            if app.workspace.theme.is_none() {
                ui::set_theme(None, window, cx);
            }
        })
        .detach();
        i18n::select(&workspace.language);
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Find Project")));
        let tree = cx.new(|cx| TreeState::new(cx));
        cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.rebuild(cx);
            }
        })
        .detach();
        cx.subscribe(&tree, |this, _, event: &TreeEvent, cx| {
            if this.filter != Filter::All || !this.search.read(cx).value().is_empty() {
                return;
            }
            match event {
                TreeEvent::Expanded(id) => {
                    this.expanded.insert(PathBuf::from(id.as_ref() as &str));
                }
                TreeEvent::Collapsed(id) => {
                    this.expanded
                        .remove(std::path::Path::new(id.as_ref() as &str));
                }
            }
        })
        .detach();
        cx.observe(&tree, |this, tree, cx| {
            let state = tree.read(cx);
            let Some(entry) = state.selected_entry() else {
                return;
            };
            let path = PathBuf::from(entry.item().id.as_ref() as &str);
            if this.selected.as_ref() != Some(&path)
                && this
                    .nav
                    .nodes
                    .get(&path)
                    .is_some_and(|node| node.repo.is_some())
            {
                this.select(path, cx);
            }
        })
        .detach();
        let find = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Find in Terminal")));
        cx.subscribe(&find, |app, _, event: &InputEvent, cx| match event {
            InputEvent::Change => app.find_matches(cx),
            InputEvent::PressEnter { shift, .. } => app.step_match(*shift, cx),
            _ => {}
        })
        .detach();
        let filter = if workspace.start_all {
            Filter::All
        } else {
            Filter::Active
        };
        ui::set_font(workspace.font_size.unwrap_or(14), cx);
        let mut this = Self {
            setup: workspace.setup_pending.then_some(ui::Step::Welcome),
            menus: menus::MenuState::new(cx),
            panels: Default::default(),
            explorer: Explorer::new(cx),
            find,
            terminals: terminals::Terminals::new(cx),
            finding: None,
            match_index: 0,
            find_generation: 0,
            log: Default::default(),
            workspace,
            resolver: Default::default(),
            tree,
            search,
            projects: vec![],
            git: HashMap::new(),
            repositories: HashMap::new(),
            detail_task: None,
            scripts_task: None,
            script_cache: HashMap::new(),
            launching: HashSet::new(),
            github: HashMap::new(),
            nav: Default::default(),
            filter,
            tree_tabs: HashSet::from([Filter::All]),
            expanded: HashSet::new(),
            selected: None,
            scripts: vec![],
            script: None,
            sessions: HashMap::new(),
            quit_dialog: None,
            installing_update: false,
            quitting: false,
            scanning: false,
            notices: Default::default(),
            generation: 0,
            finished: Default::default(),
        };
        if this.setup.is_none() {
            this.scan(cx);
        }
        this
    }

    fn save(&mut self) {
        if let Err(e) = self.workspace.save() {
            self.notices
                .push(format!("{} · {e}", tr("Can't save workspace")));
        }
    }

    fn add_folder(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(tr("Add folders").into()),
        });
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        for path in paths {
                            if !this.workspace.roots.contains(&path) {
                                this.workspace.roots.push(path);
                            }
                        }
                        this.folders_changed(cx);
                    }
                    Ok(Err(err)) => this.notices.push(err.to_string()),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn folders_changed(&mut self, cx: &mut Context<Self>) {
        if !self.workspace.setup_pending {
            self.scan(cx);
        }
        self.save();
        cx.notify();
    }

    fn scan(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let version = self.generation;
        let roots = self.workspace.roots.clone();
        self.scanning = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let started = std::time::Instant::now();
            let (projects, errors, nav) = cx
                .background_spawn(async move {
                    let scan = projects::discover(roots);
                    let nav = navigation::Navigation::from_scan(&scan);
                    (scan.projects, scan.errors, nav)
                })
                .await;
            let repos = projects
                .iter()
                .filter(|p| p.repo == p.path)
                .map(|p| p.repo.clone())
                .collect::<Vec<_>>();
            println!(
                "Scanned {} repositories, {} subprojects in {:.2?} ({errors} unreadable folders)",
                repos.len(),
                projects.len() - repos.len(),
                started.elapsed()
            );
            if !this
                .update(cx, |app, cx| {
                    if app.generation != version {
                        return false;
                    }
                    app.scanning = false;
                    app.record(format!(
                        "{} ({}) · {}",
                        tr("Projects"),
                        projects.len(),
                        i18n::interpolate("Unreadable folders: {}", &[&errors])
                    ));
                    app.projects = projects;
                    app.expanded.extend(
                        nav.roots
                            .iter()
                            .filter(|p| !app.nav.roots.contains(p))
                            .cloned(),
                    );
                    app.nav = nav;
                    app.script_cache
                        .retain(|p, _| app.nav.nodes.contains_key(p));
                    app.repositories
                        .retain(|p, r| r.busy.is_some() || app.nav.nodes.contains_key(p));
                    app.git.clear();
                    app.github.clear();
                    if errors > 0 {
                        app.notices
                            .push(i18n::interpolate("Unreadable folders: {}", &[&errors]));
                    }
                    if let Some(selected) = app
                        .selected
                        .clone()
                        .filter(|path| app.projects.iter().any(|p| p.path == *path))
                    {
                        app.select(selected, cx);
                    } else if let Some(p) = app
                        .projects
                        .iter()
                        .find(|p| app.workspace.active.contains(&p.path))
                        .or_else(|| app.projects.iter().find(|p| p.has_package))
                        .or_else(|| app.projects.first())
                    {
                        app.expanded.extend(
                            p.path
                                .ancestors()
                                .skip(1)
                                .take_while(|d| app.nav.nodes.contains_key(*d))
                                .map(|d| d.to_owned()),
                        );
                        app.select(p.path.clone(), cx);
                    } else {
                        app.change_project(None, cx);
                        app.scripts_task = None;
                        app.detail_task = None;
                        app.script = None;
                        app.scripts.clear();
                    }
                    app.rebuild(cx);
                    true
                })
                .unwrap_or(false)
            {
                return;
            }
            let mut first = true;
            loop {
                let Ok(Some(wanted)) = this.read_with(cx, |app, _| {
                    if app.generation != version {
                        return None;
                    }
                    Some(
                        repos
                            .iter()
                            .filter(|repo| {
                                first
                                    || (app.repo() != Some(*repo)
                                        && app.projects.iter().any(|p| {
                                            p.repo == **repo
                                                && (app.workspace.active.contains(&p.path)
                                                    || app.running(&p.path))
                                        }))
                            })
                            .cloned()
                            .collect::<Vec<_>>(),
                    )
                }) else {
                    break;
                };
                for batch in wanted.chunks(6) {
                    let paths = batch.to_vec();
                    let updates = cx
                        .background_spawn(async move {
                            paths
                                .into_iter()
                                .map(|p| {
                                    let state = projects::dirty(&p);
                                    let url = if first { projects::github(&p) } else { None };
                                    (p, state, url)
                                })
                                .collect::<Vec<_>>()
                        })
                        .await;
                    if !this
                        .update(cx, |app, cx| {
                            if app.generation != version {
                                return false;
                            }
                            let mut changed = false;
                            for (path, value, url) in updates {
                                if let Some(url) = url {
                                    app.github.insert(path.clone(), url);
                                }
                                changed |= app.git.insert(path, value) != Some(value);
                            }
                            if changed {
                                cx.notify();
                            }
                            true
                        })
                        .unwrap_or(false)
                    {
                        return;
                    }
                }
                first = false;
                cx.background_executor()
                    .timer(Duration::from_secs(15))
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if app.generation == version && app.detail_task.is_none() {
                        app.refresh_git(Duration::ZERO, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn running(&self, path: &PathBuf) -> bool {
        self.sessions
            .iter()
            .any(|(key, s)| s.live && key.0 == *path)
    }

    fn select(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.select_project(path, None, cx);
    }

    fn select_project(
        &mut self,
        path: PathBuf,
        runner: Option<(AnyWindowHandle, ui::RunnerAction)>,
        cx: &mut Context<Self>,
    ) {
        if self.selected.as_ref() != Some(&path) {
            self.change_project(Some(path.clone()), cx);
            self.terminals.profiles = Default::default();
            self.script = None;
            self.scripts = self
                .script_cache
                .get(&path)
                .cloned()
                .unwrap_or_default()
                .tasks;
            self.sync_scripts(&path);
        }
        self.refresh_git(Duration::from_millis(200), cx);
        // Replacing the task cancels delivery from an earlier selection.
        self.scripts_task = Some(cx.spawn(async move |this, cx| {
            let dir = path.clone();
            let (result, profiles, config) = cx
                .background_spawn(async move {
                    let config = runner.map(|(handle, action)| {
                        (handle, action, project_config::RunnerConfig::load(&dir))
                    });
                    (package::load(&dir), profiles::Profiles::load(&dir), config)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.selected.as_ref() != Some(&path) {
                    return;
                }
                app.terminals.profiles = profiles;
                let package = result.unwrap_or_else(|e| {
                    app.notices.push(format!("package.json · {e}"));
                    Default::default()
                });
                app.scripts = package.tasks.clone();
                app.script_cache.insert(path.clone(), package);
                app.sync_scripts(&path);
                app.scripts_task = None;
                cx.notify();
            });
            if let Some((handle, action, config)) = config {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = this.update(cx, |app, cx| {
                        if app.selected.as_ref() != Some(&path)
                            || app.quitting
                            || window.has_active_dialog(cx)
                        {
                            return;
                        }
                        match config {
                            Ok(config) => app.project_runner(path, config, action, window, cx),
                            Err(err) => app
                                .notices
                                .push(format!("{} · {err}", project_config::RUNNER_FILE)),
                        }
                        cx.notify();
                    });
                });
            }
        }));
        cx.notify();
    }

    fn sync_scripts(&mut self, path: &PathBuf) {
        for (key, s) in &self.sessions {
            if &key.0 == path
                && (s.live || s.unread_failure)
                && !self.scripts.iter().any(|(n, _)| *n == key.1)
            {
                self.scripts.push((key.1.clone(), s.command.clone()));
            }
        }
        self.scripts
            .sort_by_key(|(task, _)| *task == package::Task::Install);
        if !self
            .scripts
            .iter()
            .any(|(s, _)| Some(s) == self.script.as_ref())
        {
            self.script = self
                .scripts
                .iter()
                .find(|(n, _)| {
                    self.sessions
                        .get(&Key(path.clone(), n.clone()))
                        .is_some_and(|s| s.live)
                })
                .or_else(|| {
                    self.scripts
                        .iter()
                        .find(|(n, _)| matches!(n, package::Task::Script(s) if s == "dev"))
                })
                .or_else(|| self.scripts.first())
                .map(|(n, _)| n.clone());
        }
    }

    fn toggle_active(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !self.workspace.active.remove(&path) {
            self.workspace.active.insert(path);
        }
        self.save();
        self.rebuild(cx);
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let items = self.nav.items(
            &query,
            self.filter,
            !self.tree_tabs.contains(&self.filter),
            &self.expanded,
            &|path| match self.filter {
                Filter::All => true,
                Filter::Active => self.workspace.active.contains(path),
                Filter::Running => self.running(path),
            },
        );
        let selected = self
            .selected
            .as_ref()
            .map(|p| SharedString::from(p.to_string_lossy().into_owned()));
        self.tree.update(cx, |tree, cx| {
            tree.set_items(items, cx);
            tree.set_selected_index(selected.as_ref().and_then(|id| tree.index_of(id)), cx);
        });
        cx.notify();
    }

    fn key(&self) -> Option<Key> {
        if self.explorer.mode != Mode::Scripts {
            return None;
        }
        if self
            .repo()
            .and_then(|r| self.repositories.get(r))
            .is_some_and(|s| s.show)
        {
            return None;
        }
        Some(Key(self.selected.clone()?, self.script.clone()?))
    }

    fn start(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        if self.quitting
            || self.sessions.get(&key).is_some_and(|s| s.live)
            || !self.launching.insert(key.clone())
        {
            return;
        }
        let resolver = self.resolver.clone();
        let mode = self.workspace.package_resolution;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let target = key.clone();
            let command = cx
                .background_spawn(async move {
                    let package = package::load(&target.0)?;
                    let Some((_, command)) = package.tasks.into_iter().find(|s| s.0 == target.1)
                    else {
                        return Ok::<_, anyhow::Error>(None);
                    };
                    let resolved = resolver.resolve(&target.0, package.manager, mode)?;
                    Ok(Some((command, resolved)))
                })
                .await;
            let _ = this.update_in(cx, |app, win, cx| {
                app.launching.remove(&key);
                if app.quitting {
                    return;
                }
                match command {
                    Ok(Some((cmd, resolved))) => {
                        app.launch(key, cmd, resolved, win, cx);
                        if app.quit_dialog.is_some() {
                            win.refresh();
                        }
                    }
                    result => {
                        let error = match result {
                            Err(e) => format!("{} · {e:#}", tr("Launch failed")),
                            _ => tr("Script missing").to_owned(),
                        };
                        let message = format!("{error} · {} / {}", key.0.display(), key.1);
                        app.record(message.clone());
                        app.notices.push(message);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn launch(
        &mut self,
        key: Key,
        command: String,
        resolved: environment::Resolved,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (task, rx) = match runner::launch(&key, &resolved, window, cx) {
            Ok(pair) => pair,
            Err(e) => {
                self.notices.push(e.to_string());
                cx.notify();
                return;
            }
        };
        self.record(format!(
            "{} · {} / {}",
            tr("Starting"),
            key.0.display(),
            key.1
        ));
        self.finished.retain(|k| k != &key);
        self.sessions.insert(
            key.clone(),
            Session {
                console: None,
                status: "Starting".into(),
                live: true,
                unread_failure: false,
                restart: false,
                command,
                manager: resolved.manager,
                executable: resolved.executable,
            },
        );
        self.rebuild(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let ok = this
                .update_in(cx, |app, win, cx| {
                    let focus = app.key().as_ref() == Some(&key);
                    let Some(session) = app.sessions.get_mut(&key) else {
                        return false;
                    };
                    match result {
                        Ok(builder) => {
                            let console = Console::new(builder, cx);
                            if focus && !win.has_active_dialog(cx) {
                                win.focus(&console.view.focus_handle(cx), cx);
                            }
                            if session.status == "Stopping" {
                                console.stop(cx);
                            } else {
                                session.status = "Running".into();
                            }
                            session.console = Some(console);
                            // A quit can be confirmed while the PTY is still starting.
                            if app.quitting {
                                app.control(key.clone(), "Kill", cx);
                            }
                            cx.notify();
                            true
                        }
                        Err(e) => {
                            let message = format!("{} · {e}", tr("Launch failed"));
                            session.live = false;
                            session.status = message.clone();
                            session.unread_failure = true;
                            app.record(message.clone());
                            app.notices.push(message);
                            app.rebuild(cx);
                            app.update_quit(win, cx);
                            false
                        }
                    }
                })
                .unwrap_or(false);
            if !ok {
                return;
            }
            let status = rx.recv().await.ok().flatten();
            let _ = this.update_in(cx, |app, win, cx| {
                let Some(s) = app.sessions.get_mut(&key) else {
                    return;
                };
                s.live = false;
                s.unread_failure = run_failed(&s.status, status.map(|exit| exit.success()));
                if !app.workspace.hide_exit_codes
                    && let Some(code) = status.and_then(|v| v.code())
                    && let Some(console) = &s.console
                {
                    console.finish(code, cx);
                }
                s.status = match s.status.as_str() {
                    "Stopping" => "Stopped".into(),
                    "Killing" => "Killed".into(),
                    _ => status
                        .and_then(|v| v.code())
                        .map_or_else(|| "Stopped".into(), |c| format!("{} {c}", tr("Exit code"))),
                };
                let restart = s.restart;
                let status = s.status.clone();
                app.record(format!("{} / {} · {}", key.0.display(), key.1, tr(&status)));
                app.finished.push_back(key.clone());
                if app.finished.len() > 8 {
                    let visible = app.key();
                    // Prefer retaining unread failures within the console history limit.
                    if let Some((index, _)) = app
                        .finished
                        .iter()
                        .enumerate()
                        .filter(|(_, k)| Some(*k) != visible.as_ref())
                        .min_by_key(|(_, k)| app.sessions[*k].unread_failure)
                    {
                        let oldest = app.finished.remove(index).unwrap();
                        app.sessions.remove(&oldest);
                    }
                }
                app.rebuild(cx);
                if restart {
                    app.start(key, win, cx);
                }
                app.update_quit(win, cx);
            });
        })
        .detach();
    }

    fn has_open_work(&self) -> bool {
        self.terminals.live()
            || self.sessions.values().any(|session| session.live)
            || !self.explorer.unsaved().is_empty()
    }

    fn can_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.installing_update {
            return false;
        }
        if !self.has_open_work() {
            return true;
        }
        if self.quit_dialog.is_none() && !self.quitting {
            self.quit_dialog = Some(Self::open_quit_dialog(cx.entity(), window, cx));
        }
        false
    }

    fn dismiss_quit_dialog(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(id) = self.quit_dialog.take() {
            window.close_dialog_by_id(id, cx);
        }
    }

    fn kill_and_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_quit_dialog(window, cx);
        self.quitting = true;
        for id in self.terminals.tabs.keys().copied().collect::<Vec<_>>() {
            self.close_tab(id, false, window, cx);
        }
        for key in self.running_keys() {
            self.control(key, "Kill", cx);
        }
        self.update_quit(window, cx);
    }

    fn update_quit(&mut self, window: &mut Window, cx: &mut App) {
        if self.terminals.live() || self.sessions.values().any(|session| session.live) {
            if self.quit_dialog.is_some() {
                window.refresh();
            }
        } else if self.quitting {
            window.remove_window();
        } else if self.explorer.unsaved().is_empty() {
            // The last script finished while the user was reading the warning.
            self.dismiss_quit_dialog(window, cx);
        }
    }

    fn control(&mut self, key: Key, action: &str, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.get_mut(&key).filter(|s| s.live) else {
            return;
        };
        let Some(console) = &session.console else {
            if action == "Stop" {
                session.status = "Stopping".into();
                cx.notify();
            }
            return;
        };
        // A restart has already sent the kill signal. Cancel the relaunch
        // without signaling a process that may already have exited.
        if action == "Kill" && (session.restart || session.status == "Killing") {
            session.restart = false;
            session.status = "Killing".into();
            cx.notify();
            return;
        }
        session.restart = action == "Restart";
        if action == "Stop" {
            console.stop(cx);
            session.status = "Stopping".into();
        } else {
            match console.process.kill() {
                Ok(()) => {
                    session.status = if session.restart {
                        "Restarting"
                    } else {
                        "Killing"
                    }
                    .into()
                }
                Err(e) => {
                    self.quitting = false;
                    self.notices
                        .push(format!("{} · {e}", tr("Couldn't stop process")));
                    session.restart = false;
                }
            }
        }
        cx.notify();
    }
}

impl Drop for Launcher {
    fn drop(&mut self) {
        for session in self.sessions.values().filter(|s| s.live) {
            if let Some(c) = &session.console {
                let _ = c.process.kill();
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn set_dock_icon() {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    // Cargo launches the executable directly, without a Finder bundle.
    let main_thread = MainThreadMarker::new().expect("GPUI must launch on the main thread");
    let data = NSData::with_bytes(include_bytes!("../assets/Multi-Launcher.icns"));
    if let Some(icon) = NSImage::initWithData(NSImage::alloc(), &data) {
        let app = NSApplication::sharedApplication(main_thread);
        // SAFETY: AppKit receives a non-null image on the main thread.
        unsafe { app.setApplicationIconImage(Some(&icon)) };
    }
}

// AppKit sends Dock Quit to the application delegate, bypassing both the
// Quit menu action and windowShouldClose. GPUI only exposes a post-quit hook.
#[cfg(target_os = "macos")]
fn install_dock_quit() -> async_channel::Receiver<()> {
    use objc2::{
        ffi,
        runtime::{AnyClass, AnyObject, MethodImplementation, Sel},
        sel,
    };
    use objc2_app_kit::NSApplicationTerminateReply as Reply;
    static QUIT: std::sync::OnceLock<async_channel::Sender<()>> = std::sync::OnceLock::new();

    extern "C-unwind" fn should_terminate(_: *mut AnyObject, _: Sel, _: *mut AnyObject) -> Reply {
        // Never re-enter GPUI during an AppKit callback. Once the last window
        // closes, the channel is closed and GPUI's final quit can proceed.
        match QUIT.get().map(|tx| tx.try_send(())) {
            None | Some(Err(async_channel::TrySendError::Closed(_))) => Reply::TerminateNow,
            _ => Reply::TerminateCancel,
        }
    }

    let (tx, rx) = async_channel::bounded(1);
    QUIT.set(tx).unwrap();
    let delegate = AnyClass::get(c"GPUIApplicationDelegate").expect("GPUI application delegate");
    let callback =
        should_terminate as extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> Reply;
    // SAFETY: Add only the missing optional delegate method, with the 64-bit
    // NSUInteger return and object argument specified by NSApplicationDelegate.
    unsafe {
        ffi::class_addMethod(
            std::ptr::from_ref(delegate).cast_mut(),
            sel!(applicationShouldTerminate:),
            callback.__imp(),
            c"Q@:@".as_ptr(),
        );
    }
    rx
}

fn main() {
    #[cfg(windows)]
    if std::env::args().nth(1).as_deref() == Some("--package") {
        let code = runner::run_child(
            &std::env::args().nth(2).unwrap_or_default(),
            std::env::args().nth(3),
        )
        .unwrap_or_else(|e| {
            eprintln!("{e}");
            1
        });
        std::process::exit(code);
    }
    #[cfg(windows)]
    unsafe {
        // Drop the extra console created by Explorer, preserving an existing shell.
        use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
        let mut pids = [0; 2];
        if GetConsoleProcessList(pids.as_mut_ptr(), 2) == 1 {
            FreeConsole();
        }
    }
    let application = gpui_platform::application();
    #[cfg(target_os = "macos")]
    let dock_quit = install_dock_quit();
    application
        .with_assets(assets::LauncherAssets)
        .run(move |cx: &mut App| {
            #[cfg(target_os = "macos")]
            set_dock_icon();
            gpui_component::init(cx);
            boltz_terminal::init(cx);
            ui::configure(cx);
            #[cfg(target_os = "macos")]
            {
                let requests = dock_quit.clone();
                cx.spawn(async move |cx| {
                    while requests.recv().await.is_ok() {
                        cx.update(|cx| {
                            cx.activate(true);
                            cx.dispatch_action(&menus::Command::Quit);
                        });
                    }
                })
                .detach();
            }
            cx.on_window_closed(move |cx, _| {
                if cx.windows().is_empty() {
                    #[cfg(target_os = "macos")]
                    dock_quit.close();
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1260.), px(790.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(860.), px(520.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Multi-Launcher".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |window, cx| {
                    let view = cx.new(|cx| Launcher::new(window, cx));
                    menus::install(&view, window, cx);
                    updates::whats_new::schedule(&view, window, cx);
                    let launcher = view.downgrade();
                    window.on_window_should_close(cx, move |window, cx| {
                        launcher
                            .update(cx, |app, cx| app.can_close(window, cx))
                            .unwrap_or(true)
                    });
                    cx.new(|cx| Root::new(view, window, cx))
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
