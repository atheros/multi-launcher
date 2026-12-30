use boltz_terminal::{
    PathStyle, Shell, Terminal, TerminalBuilder, TerminalMode, TerminalSettings, TerminalView,
};
use gpui::{App, Context, Entity, Window};
use std::{path::PathBuf, process::ExitStatus, time::Duration};

use crate::package::Task;
#[derive(Clone, Debug, Hash, Eq, PartialEq, Ord, PartialOrd)]
pub struct Key(pub PathBuf, pub Task);

pub struct Console {
    pub term: Entity<Terminal>,
    pub view: Entity<TerminalView>,
    pub process: Process,
}

pub fn launch(
    key: &Key,
    manager: &str,
    window: &Window,
    cx: &App,
) -> anyhow::Result<(
    gpui::Task<anyhow::Result<TerminalBuilder>>,
    async_channel::Receiver<Option<ExitStatus>>,
)> {
    let (program, args) = command(key, manager)?;
    spawn(key.0.clone(), program, args, window, cx)
}

pub fn spawn(
    dir: PathBuf,
    program: String,
    args: Vec<String>,
    window: &Window,
    cx: &App,
) -> anyhow::Result<(
    gpui::Task<anyhow::Result<TerminalBuilder>>,
    async_channel::Receiver<Option<ExitStatus>>,
)> {
    let settings = TerminalSettings::get_global(cx);
    let (tx, rx) = async_channel::bounded(2);

    let shell = Shell::WithArguments {
        program,
        args,
        title_override: None,
    };
    let task = TerminalBuilder::new(
        Some(dir),
        TerminalMode::interactive_with_completion(tx),
        shell,
        settings.env.clone(),
        settings.cursor_shape,
        settings.alternate_scroll,
        Some(2000),
        settings.path_hyperlink_regexes.clone(),
        Duration::from_millis(settings.path_hyperlink_timeout_ms),
        false,
        window.window_handle().window_id().as_u64(),
        cx,
        vec![],
        PathStyle::local(),
    );
    Ok((task, rx))
}

pub fn exit_line(code: i32, width: usize) -> String {
    let label = format!(" {} {code} ", crate::tr("Exit code"));
    let gap = width.saturating_sub(label.chars().count());
    format!(
        "{}{}{}",
        "─".repeat(gap / 2),
        label,
        "─".repeat(gap - gap / 2)
    )
}

#[test]
fn exit_marker_is_centered_even_in_narrow_terminals() {
    assert_eq!(exit_line(1, 17), "── Exit code 1 ──");
    assert_eq!(exit_line(0, 3), " Exit code 0 ");
}

impl Console {
    pub fn finish(&self, code: i32, cx: &mut App) {
        self.term.update(cx, |term, cx| {
            let width = term
                .last_content()
                .terminal_bounds
                .num_columns()
                .clamp(1, 1024);
            let line = exit_line(code, width);
            let color = if code == 0 { 32 } else { 31 };
            term.write_output(
                format!("\x1b[0m\r\n\x1b[1;{color}m{line}\x1b[0m\r\n").as_bytes(),
                cx,
            );
        });
    }
    pub fn new<T: 'static>(builder: TerminalBuilder, cx: &mut Context<T>) -> Self {
        use gpui::AppContext;
        let term = cx.new(|cx| builder.subscribe(cx));
        let process = Process::new(
            term.read(cx)
                .pid_getter()
                .map(|p| p.fallback_pid().as_u32())
                .unwrap_or(0),
        );
        let view = cx.new(|cx| TerminalView::new(term.clone(), cx));
        Self {
            term,
            view,
            process,
        }
    }
    pub fn stop(&self, cx: &mut App) {
        self.term.update(cx, |term, _| term.input(vec![3]));
    }
}

#[cfg(unix)]
fn command(key: &Key, manager: &str) -> anyhow::Result<(String, Vec<String>)> {
    let args = match &key.1 {
        Task::Script(name) => vec!["run".into(), name.clone()],
        Task::Install => vec!["install".into()],
    };
    if key.0.ancestors().any(|dir| dir.join(".nvmrc").is_file()) {
        let nvm = std::env::var_os("NVM_DIR")
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|p| p.join(".nvm")));
        if let Some(script) = nvm.map(|p| p.join("nvm.sh")).filter(|p| p.is_file()) {
            // nvm reads .nvmrc itself. Never interpolate repository data into shell code.
            let mut bash = vec![
                "-c".into(),
                r#". "$0" --no-use && nvm use --silent && exec "$@""#.into(),
                script.to_string_lossy().into_owned(),
                manager.into(),
            ];
            bash.extend(args);
            return Ok(("/bin/bash".into(), bash));
        }
    }
    Ok((manager.into(), args))
}

#[cfg(unix)]
pub struct Process(u32);
#[cfg(unix)]
impl Process {
    fn new(pid: u32) -> Self {
        Self(pid)
    }
    pub fn kill(&self) -> std::io::Result<()> {
        // The PTY child starts a new session. Never signal our own group.
        if self.0 > 1
            && unsafe { libc::getpgid(self.0 as i32) } == self.0 as i32
            && unsafe { libc::killpg(self.0 as i32, libc::SIGKILL) } == 0
        {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }
}

#[cfg(windows)]
pub use win::{Process, run_child};
#[cfg(windows)]
fn command(key: &Key, manager: &str) -> anyhow::Result<(String, Vec<String>)> {
    let exe = std::env::current_exe()?;
    let mut args = vec!["--package".into(), manager.into()];
    if let Task::Script(name) = &key.1 {
        args.push(name.clone());
    }
    Ok((format!("\"{}\"", exe.display()), args))
}

#[cfg(windows)]
mod win {
    use std::{io, mem, process::Command, ptr};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::{Console::*, JobObjects::*, Threading::*},
    };

    pub struct Process(HANDLE);
    impl Process {
        pub(super) fn new(pid: u32) -> Self {
            Self(unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) })
        }
        pub fn kill(&self) -> io::Result<()> {
            if unsafe { TerminateProcess(self.0, 1) } == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        }
    }
    impl Drop for Process {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    unsafe extern "system" fn interrupt(event: u32) -> i32 {
        // Let the package manager and its children handle Ctrl+C while we wait for their exit.
        i32::from(event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT)
    }

    fn node_version(home: &std::path::Path, spec: &str) -> anyhow::Result<std::path::PathBuf> {
        let spec = spec.trim().trim_start_matches('v');
        let prefix: Vec<_> = spec
            .split('.')
            .map(str::parse::<u64>)
            .collect::<Result<_, _>>()?;
        std::fs::read_dir(home)?
            .flatten()
            .filter_map(|entry| {
                let v =
                    semver::Version::parse(entry.file_name().to_str()?.strip_prefix('v')?).ok()?;
                ([v.major, v.minor, v.patch].starts_with(&prefix)
                    && entry.path().join("node.exe").is_file())
                .then(|| (v, entry.path()))
            })
            .max()
            .map(|(_, p)| p)
            .ok_or_else(|| anyhow::anyhow!("Node {spec} is not installed in {}", home.display()))
    }

    #[test]
    fn nvm_selects_highest_matching_installed_version() {
        let root = tempfile::tempdir().unwrap();
        for v in ["v20.9.0", "v20.11.0", "v22.1.0"] {
            let path = root.path().join(v);
            std::fs::create_dir(&path).unwrap();
            std::fs::write(path.join("node.exe"), "").unwrap();
        }
        assert!(
            node_version(root.path(), "20")
                .unwrap()
                .ends_with("v20.11.0")
        );
        assert!(
            node_version(root.path(), "v20.9.0")
                .unwrap()
                .ends_with("v20.9.0")
        );
        assert!(node_version(root.path(), "18").is_err());
    }

    pub fn run_child(manager: &str, name: Option<String>) -> anyhow::Result<i32> {
        anyhow::ensure!(
            matches!(manager, "npm" | "yarn" | "pnpm" | "bun"),
            "Unknown package manager"
        );
        let args = if let Some(name) = name.as_deref() {
            anyhow::ensure!(
                !name.is_empty()
                    && name
                        .chars()
                        .all(|c| c.is_alphanumeric() || " ._:/@+-".contains(c)),
                "Unsupported Windows script name: {name:?}"
            );
            vec!["run", name]
        } else {
            vec!["install"]
        };
        // Only this short-lived supervisor owns the job handle. Windows closes
        // it on normal exit and forced termination, taking descendants with it.
        unsafe {
            let job = CreateJobObjectW(ptr::null(), ptr::null());
            if job.is_null() {
                return Err(io::Error::last_os_error().into());
            }
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                mem::size_of_val(&limits) as u32,
            ) == 0
                || AssignProcessToJobObject(job, GetCurrentProcess()) == 0
                || SetConsoleCtrlHandler(Some(interrupt), 1) == 0
            {
                return Err(io::Error::last_os_error().into());
            }
        }
        // Avoid cmd's interactive "Terminate batch job?" prompt on Ctrl+C.
        let mut dirs: Vec<_> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|p| p.is_absolute())
            .collect();
        if let Some(home) = std::env::var_os("NVM_HOME")
            && let Some(file) = std::env::current_dir()?
                .ancestors()
                .map(|p| p.join(".nvmrc"))
                .find(|p| p.is_file())
        {
            let spec = std::fs::read_to_string(file)?;
            dirs.insert(0, node_version(home.as_ref(), &spec)?);
        }
        let mut command = None;
        for dir in &dirs {
            if manager == "npm"
                && dir.join("node.exe").is_file()
                && dir.join("node_modules/npm/bin/npm-cli.js").is_file()
            {
                let mut npm = Command::new(dir.join("node.exe"));
                npm.arg(dir.join("node_modules/npm/bin/npm-cli.js"));
                command = Some(npm);
                break;
            }
            if let Some(path) = ["exe", "cmd", "bat"]
                .into_iter()
                .map(|ext| dir.join(format!("{manager}.{ext}")))
                .find(|p| p.is_file())
            {
                command = Some(Command::new(path));
                break;
            }
        }
        let exit = command
            .ok_or_else(|| anyhow::anyhow!("{manager} not found on PATH"))?
            .env("PATH", std::env::join_paths(&dirs)?)
            .args(args)
            .status()?;
        Ok(exit.code().unwrap_or(1))
    }
}
