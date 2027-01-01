use super::*;
use std::{collections::BTreeMap, path::Path};

#[derive(PartialEq)]
pub enum Target {
    Script(Key),
    Tab(usize),
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Launch {
    pub profile: Option<profiles::Profile>,
    pub session: Option<String>,
    pub kill: bool,
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

impl Launch {
    pub fn local(name: &str, program: PathBuf) -> Self {
        Self {
            profile: None,
            session: None,
            kill: false,
            name: name.to_string(),
            program: program.to_string_lossy().into_owned(),
            args: vec![],
            cwd: PathBuf::new(),
        }
    }
    fn spawn(
        &self,
        project: &Path,
        window: &Window,
        cx: &App,
    ) -> anyhow::Result<(
        Task<anyhow::Result<boltz_terminal::TerminalBuilder>>,
        async_channel::Receiver<Option<std::process::ExitStatus>>,
    )> {
        let program = if cfg!(windows) {
            format!("\"{}\"", self.program)
        } else {
            self.program.clone()
        };
        runner::spawn(
            project.join(&self.cwd),
            program,
            self.args.clone(),
            None,
            window,
            cx,
        )
    }
}

pub fn executable(name: &str) -> Option<PathBuf> {
    let program = Path::new(name);
    let mut dirs = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .collect::<Vec<_>>();
    #[cfg(unix)]
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/bin", "/usr/bin"].map(PathBuf::from));
    #[cfg(windows)]
    if let Some(base) = std::env::var_os("ProgramFiles") {
        dirs.push(PathBuf::from(&base).join("PowerShell/7"));
    }
    dirs.into_iter()
        .map(|dir| dir.join(program))
        .map(|p| {
            if cfg!(windows) && p.extension().is_none() {
                p.with_extension("exe")
            } else {
                p
            }
        })
        .find(|p| p.is_file())
}

#[cfg(any(windows, test))]
fn distros(bytes: &[u8]) -> Vec<String> {
    let text = if bytes.contains(&0) {
        String::from_utf16_lossy(
            &bytes
                .chunks_exact(2)
                .map(|p| u16::from_le_bytes([p[0], p[1]]))
                .collect::<Vec<_>>(),
        )
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains(char::is_control))
        .map(String::from)
        .collect()
}

fn installed() -> Vec<Launch> {
    let mut choices = vec![];
    #[cfg(unix)]
    {
        if let Some(shell) = std::env::var_os("SHELL")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.is_file())
        {
            choices.push(Launch::local(&projects::name(&shell), shell));
        }
        for name in ["zsh", "bash", "fish", "pwsh", "sh"] {
            if let Some(p) = executable(name)
                && !choices.iter().any(|c| c.program == p.to_string_lossy())
            {
                choices.push(Launch::local(name, p));
            }
        }
    }
    #[cfg(windows)]
    {
        for (name, exe) in [
            ("PowerShell 7", "pwsh"),
            ("Windows PowerShell", "powershell"),
            ("Command Prompt", "cmd"),
        ] {
            if let Some(p) = executable(exe) {
                choices.push(Launch::local(name, p));
            }
        }
        let git = std::env::var_os("ProgramFiles")
            .map(|d| PathBuf::from(d).join("Git/bin/bash.exe"))
            .filter(|p| p.is_file())
            .or_else(|| {
                executable("git")?
                    .parent()?
                    .parent()
                    .map(|p| p.join("bin/bash.exe"))
                    .filter(|p| p.is_file())
            });
        if let Some(p) = git {
            let mut shell = Launch::local("Git Bash", p);
            shell.args = vec!["-i".into()];
            choices.push(shell);
        }
    }
    choices
}

pub struct Tab {
    pub path: PathBuf,
    pub title: String,
    pub spec: Launch,
    pub console: Option<Console>,
    pub status: String,
    pub live: bool,
    pub unread_failure: bool,
    focus: Option<Subscription>,
    closing: bool,
    restart: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Split {
    pub first: usize,
    pub second: usize,
    pub stacked: bool,
}
#[derive(Default)]
pub struct Terminals {
    pub splits: HashMap<PathBuf, Split>,
    pub choices: Vec<Launch>,
    pub profiles: profiles::Profiles,
    pub tabs: BTreeMap<usize, Tab>,
    pub selected: HashMap<PathBuf, usize>,
    next: usize,
}
impl Terminals {
    pub fn new(_cx: &mut Context<Launcher>) -> Self {
        #[cfg(windows)]
        _cx.spawn(async |owner, cx| {
            use std::os::windows::process::CommandExt;
            let wsl = cx
                .background_spawn(async {
                    let path = executable("wsl")?;
                    let output = std::process::Command::new(&path)
                        .creation_flags(0x08000000)
                        .args(["--list", "--quiet"])
                        .output()
                        .ok()?;
                    if !output.status.success() {
                        return None;
                    }
                    Some((path, distros(&output.stdout)))
                })
                .await;
            if let Some((path, names)) = wsl {
                let _ = owner.update(cx, |app, cx| {
                    for name in names {
                        let mut shell = Launch::local(&format!("WSL · {name}"), path.clone());
                        shell.args = vec!["--distribution".into(), name];
                        app.terminals.choices.push(shell);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        let mut state = Self::default();
        state.choices = installed();
        state
    }
    pub fn active(&self, path: &Path) -> Option<usize> {
        self.selected.get(path).copied()
    }
    pub fn live(&self) -> bool {
        self.tabs.values().any(|t| t.live)
    }
    pub fn count(&self, path: Option<&PathBuf>) -> usize {
        self.tabs
            .values()
            .filter(|t| Some(&t.path) == path && t.live)
            .count()
    }
    pub fn quit_summary(&self) -> String {
        let n = self.tabs.values().filter(|t| t.live).count();
        if n == 0 {
            String::new()
        } else {
            i18n::interpolate(
                "Terminals closing: {}. tmux will disconnect. Other commands may be interrupted.",
                &[&n],
            )
        }
    }
    pub fn select(&mut self, path: PathBuf, id: usize) {
        if let Some(pair) = self.splits.get_mut(&path)
            && ![pair.first, pair.second].contains(&id)
        {
            if self.selected.get(&path) == Some(&pair.first) {
                pair.first = id
            } else {
                pair.second = id
            }
        }
        self.selected.insert(path, id);
    }
    fn remove(&mut self, id: usize) {
        let Some(tab) = self.tabs.remove(&id) else {
            return;
        };
        if let Some(pair) = self.splits.get(&tab.path).copied()
            && [pair.first, pair.second].contains(&id)
        {
            self.splits.remove(&tab.path);
            self.selected.insert(
                tab.path,
                if pair.first == id {
                    pair.second
                } else {
                    pair.first
                },
            );
            return;
        }
        if self.active(&tab.path) == Some(id) {
            self.selected.remove(&tab.path);
            if let Some((&other, _)) = self.tabs.iter().rev().find(|(_, t)| t.path == tab.path) {
                self.selected.insert(tab.path, other);
            }
        }
    }
}

impl Launcher {
    pub fn new_shell(
        &mut self,
        choice: Option<Launch>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.selected.clone() else {
            return;
        };
        let Some(spec) = choice.or_else(|| {
            self.terminals
                .choices
                .iter()
                .find(|c| c.name == self.workspace.shell)
                .or_else(|| self.terminals.choices.first())
                .cloned()
        }) else {
            self.notices.push(tr("No shell available").into());
            cx.notify();
            return;
        };
        let mut title = spec.name.clone();
        let mut n = 1;
        while self
            .terminals
            .tabs
            .values()
            .any(|t| t.path == path && t.title == title)
        {
            n += 1;
            title = format!("{} {n}", spec.name);
        }
        self.terminals.next += 1;
        let id = self.terminals.next;
        self.terminals.select(path.clone(), id);
        self.switch_mode(Mode::Terminals, cx);
        self.spawn_tab(id, path, title, spec, window, cx);
    }
    fn spawn_tab(
        &mut self,
        id: usize,
        path: PathBuf,
        title: String,
        spec: Launch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.quitting {
            return;
        }
        let (task, rx) = match spec.spawn(&path, window, cx) {
            Ok(pair) => pair,
            Err(e) => {
                self.notices.push(e.to_string());
                cx.notify();
                return;
            }
        };
        self.terminals.tabs.insert(
            id,
            Tab {
                path,
                title,
                spec,
                live: true,
                unread_failure: false,
                focus: None,
                console: None,
                status: "Starting".into(),
                closing: false,
                restart: false,
            },
        );
        cx.notify();
        cx.spawn_in(window, async move |owner, cx| {
            let result = task.await;
            let started = owner
                .update_in(cx, |app, win, cx| {
                    let active = app.active_tab() == Some(id);
                    let Some(tab) = app.terminals.tabs.get_mut(&id) else {
                        return false;
                    };
                    match result {
                        Ok(builder) => {
                            let console = Console::new(builder, cx);
                            let focus = console.view.focus_handle(cx);
                            tab.focus = Some(cx.on_focus(&focus, win, move |app, _, cx| {
                                if let Some(path) = app.selected.clone()
                                    && app.terminals.tabs.get(&id).is_some_and(|t| t.path == path)
                                    && app.active_tab() != Some(id)
                                {
                                    app.terminals.select(path, id);
                                    cx.notify();
                                }
                            }));
                            if active && !win.has_active_dialog(cx) {
                                win.focus(&console.view.focus_handle(cx), cx);
                            }
                            tab.console = Some(console);
                            tab.status = "Running".into();
                            if tab.closing {
                                let restart = tab.restart;
                                app.close_tab(id, restart, win, cx);
                            }
                            cx.notify();
                            true
                        }
                        Err(e) => {
                            app.finish_tab(id, format!("{} · {e}", tr("Failed")), true, win, cx);
                            false
                        }
                    }
                })
                .unwrap_or(false);
            if !started {
                return;
            }
            let exit = rx.recv().await.ok().flatten();
            let code = exit.and_then(|v| v.code());
            let status =
                code.map_or_else(|| "Closed".into(), |c| format!("{} {c}", tr("Exit code")));
            let _ = owner.update_in(cx, |app, win, cx| {
                if !app.workspace.hide_exit_codes
                    && let Some(code) = code
                    && let Some(console) = app
                        .terminals
                        .tabs
                        .get(&id)
                        .and_then(|tab| tab.console.as_ref())
                {
                    console.finish(code, cx);
                }
                app.finish_tab(id, status, exit.is_some_and(|s| !s.success()), win, cx)
            });
        })
        .detach();
    }
    pub fn active_tab(&self) -> Option<usize> {
        if self.explorer.mode != Mode::Terminals
            || self
                .repo()
                .and_then(|r| self.repositories.get(r))
                .is_some_and(|s| s.show)
        {
            return None;
        }
        self.terminals.active(self.selected.as_ref()?)
    }
    fn finish_tab(
        &mut self,
        id: usize,
        status: String,
        failed: bool,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.terminals.tabs.get_mut(&id) else {
            return;
        };
        tab.live = false;
        tab.unread_failure = failed && !tab.closing;
        tab.status = status;
        if tab.closing {
            let restart = tab.restart;
            self.close_tab(id, restart, win, cx);
        }
        self.update_quit(win, cx);
        cx.notify();
    }
    pub fn close_tab(
        &mut self,
        id: usize,
        restart: bool,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.terminals.tabs.get_mut(&id) else {
            return;
        };
        if restart && tab.spec.kill {
            return;
        }
        tab.closing = true;
        tab.restart = restart && !self.quitting;
        if tab.live {
            if let Some(console) = &tab.console
                && tab.status != "Closing"
            {
                match console.process.kill() {
                    Ok(()) => tab.status = "Closing".into(),
                    Err(e) => {
                        self.notices
                            .push(format!("{} · {e}", tr("Cannot close terminal")));
                        tab.closing = false;
                        tab.restart = false;
                        self.quitting = false;
                    }
                }
            }
        } else if tab.restart {
            let (path, title, spec) = (tab.path.clone(), tab.title.clone(), tab.spec.clone());
            self.spawn_tab(id, path, title, spec, win, cx);
        } else {
            self.terminals.remove(id);
        }
        cx.notify();
    }
}
impl Drop for Terminals {
    fn drop(&mut self) {
        for tab in self.tabs.values().filter(|t| t.live) {
            if let Some(console) = &tab.console {
                let _ = console.process.kill();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::distros;
    #[test]
    fn wsl_names() {
        let bytes = "\u{feff}Ubuntu\r\nDebian 12\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        assert_eq!(distros(&bytes), ["Ubuntu", "Debian 12"]);
        assert_eq!(distros(b"Fedora\n"), ["Fedora"]);
    }
}
