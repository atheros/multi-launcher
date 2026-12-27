use boltz_terminal::{
    PathStyle, Shell, Terminal, TerminalBuilder, TerminalMode, TerminalSettings, TerminalView,
};
use gpui::{App, Context, Entity, Window};
use std::{path::PathBuf, process::ExitStatus, time::Duration};

#[derive(Clone, Debug, Hash, Eq, PartialEq, Ord, PartialOrd)]
pub struct Key(pub PathBuf, pub String);

pub struct Console {
    pub term: Entity<Terminal>,
    pub view: Entity<TerminalView>,
    pub process: Process,
}

pub fn launch(
    key: &Key,
    window: &Window,
    cx: &App,
) -> anyhow::Result<(
    gpui::Task<anyhow::Result<TerminalBuilder>>,
    async_channel::Receiver<Option<ExitStatus>>,
)> {
    let (program, args) = command(&key.1)?;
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

impl Console {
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
fn command(name: &str) -> anyhow::Result<(String, Vec<String>)> {
    Ok(("npm".into(), vec!["run".into(), name.into()]))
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
fn command(name: &str) -> anyhow::Result<(String, Vec<String>)> {
    // Boltz passes the program verbatim to CreateProcessW.
    let exe = std::env::current_exe()?;
    Ok((
        format!("\"{}\"", exe.display()),
        vec!["--npm".into(), name.into()],
    ))
}

#[cfg(windows)]
mod win {
    use std::{io, mem, os::windows::process::CommandExt, process::Command, ptr};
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
        // Let npm and its children handle Ctrl+C while we wait for their exit.
        i32::from(event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT)
    }

    pub fn run_child(name: &str) -> anyhow::Result<i32> {
        anyhow::ensure!(
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || " ._:/@+-".contains(c)),
            "Unsupported Windows npm script name: {name:?}"
        );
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
        let dirs: Vec<_> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|p| p.is_absolute())
            .collect();
        let node = dirs
            .iter()
            .map(|p| p.join("node.exe"))
            .find(|p| p.is_file());
        let npm = dirs
            .iter()
            .map(|p| p.join("node_modules/npm/bin/npm-cli.js"))
            .find(|p| p.is_file());
        let exit = if let (Some(node), Some(npm)) = (node, npm) {
            Command::new(node).arg(npm).args(["run", name]).status()?
        } else {
            Command::new(std::env::var_os("COMSPEC").unwrap_or_else(|| "cmd.exe".into()))
                .raw_arg(format!("/d /v:off /c npm.cmd run \"{name}\""))
                .status()?
        };
        Ok(exit.code().unwrap_or(1))
    }
}
