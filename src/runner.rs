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
    resolved: &crate::environment::Resolved,
    window: &Window,
    cx: &App,
) -> anyhow::Result<(
    gpui::Task<anyhow::Result<TerminalBuilder>>,
    async_channel::Receiver<Option<ExitStatus>>,
)> {
    let (program, args) = command(key, resolved)?;
    spawn(
        key.0.clone(),
        program,
        args,
        Some(&resolved.path),
        window,
        cx,
    )
}

pub fn spawn(
    dir: PathBuf,
    program: String,
    args: Vec<String>,
    path: Option<&str>,
    window: &Window,
    cx: &App,
) -> anyhow::Result<(
    gpui::Task<anyhow::Result<TerminalBuilder>>,
    async_channel::Receiver<Option<ExitStatus>>,
)> {
    let settings = TerminalSettings::get_global(cx);
    let (tx, rx) = async_channel::bounded(2);

    let mut env = settings.env.clone();
    if let Some(path) = path {
        env.insert("PATH".into(), path.to_owned());
    }
    let shell = Shell::WithArguments {
        program,
        args,
        title_override: None,
    };
    let task = TerminalBuilder::new(
        Some(dir),
        TerminalMode::interactive_with_completion(tx),
        shell,
        env,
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
    pub fn new<T: 'static>(
        builder: TerminalBuilder,
        rx: async_channel::Receiver<Option<ExitStatus>>,
        cx: &mut Context<T>,
    ) -> (Self, impl Future<Output = Option<ExitStatus>> + use<T>) {
        use gpui::AppContext;
        let term = cx.new(|cx| builder.subscribe(cx));
        let pid = term
            .read(cx)
            .pid_getter()
            .map(|p| p.fallback_pid().as_u32())
            .unwrap_or(0);
        let process = Process::new(pid);
        let view = cx.new(|cx| TerminalView::new(term.clone(), cx));
        #[cfg(windows)]
        let completion = async move { rx.recv().await.ok().flatten() };
        #[cfg(unix)]
        let completion = {
            let executor = cx.background_executor().clone();
            process.wait_for_exit(rx, move |d| executor.timer(d))
        };
        (
            Self {
                term,
                view,
                process,
            },
            completion,
        )
    }
    pub fn stop(&self, cx: &mut App) {
        self.term.update(cx, |term, _| term.input(vec![3]));
    }
}

#[cfg(unix)]
fn command(
    key: &Key,
    resolved: &crate::environment::Resolved,
) -> anyhow::Result<(String, Vec<String>)> {
    let args = match &key.1 {
        Task::Script(name) => vec!["run".into(), name.clone()],
        Task::Install => vec!["install".into()],
    };
    Ok((resolved.executable.to_string_lossy().into_owned(), args))
}

#[cfg(unix)]
#[derive(Clone, Copy)]
pub struct Process(u32);
#[cfg(unix)]
impl Process {
    fn new(pid: u32) -> Self {
        Self(pid)
    }

    // The PTY reader owns waitpid. Observe its child without consuming the
    // status, even if the child has exited but hasn't been reaped yet.
    fn exited(&self) -> std::io::Result<bool> {
        if self.0 <= 1 || self.0 > i32::MAX as u32 {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        // WNOHANG may leave siginfo untouched when the child is still running.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
        if unsafe { libc::waitid(libc::P_PID, self.0, &mut info, flags) } == -1 {
            let err = std::io::Error::last_os_error();
            // Already reaped, possibly with the PID reused outside the launcher.
            if err.raw_os_error() == Some(libc::ECHILD) {
                return Ok(true);
            }
            return Err(err);
        }
        Ok(unsafe { info.si_pid() } != 0)
    }

    async fn wait_for_exit<F: Future<Output = ()>>(
        self,
        rx: async_channel::Receiver<Option<ExitStatus>>,
        timer: impl Fn(Duration) -> F,
    ) -> Option<ExitStatus> {
        // A PTY can disappear without sending completion. Give a queued
        // terminal event time to deliver the actual status before falling back.
        let fallback = async {
            loop {
                timer(Duration::from_secs(1)).await;
                if self.exited().unwrap_or(false) {
                    break;
                }
            }
            timer(Duration::from_millis(250)).await;
            None
        };
        futures_lite::future::or(async { rx.recv().await.ok().flatten() }, fallback).await
    }

    pub fn kill(&self) -> std::io::Result<()> {
        if self.exited()? {
            return Ok(());
        }
        // Only signal the PTY child's own process group.
        let pid = self.0 as i32;
        let group = unsafe { libc::getpgid(pid) };
        if group != -1 {
            if group != pid {
                return Err(std::io::Error::other(
                    "PTY child is not a process group leader",
                ));
            }
            if unsafe { libc::killpg(pid, libc::SIGKILL) } == 0 {
                return Ok(());
            }
        }
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        Err(err)
    }
}

#[cfg(windows)]
pub use win::{Process, run_child};
#[cfg(windows)]
fn command(
    key: &Key,
    resolved: &crate::environment::Resolved,
) -> anyhow::Result<(String, Vec<String>)> {
    let exe = std::env::current_exe()?;
    let mut args = vec!["--package".into(), resolved.manager.into()];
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
        let dirs: Vec<_> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|p| p.is_absolute())
            .collect();
        let executable = crate::environment::find(&dirs, manager)
            .ok_or_else(|| anyhow::anyhow!("{manager} not found on PATH"))?;
        let mut command = if executable.ends_with("node_modules/npm/bin/npm-cli.js") {
            let bin = executable.ancestors().nth(4).unwrap();
            let mut npm = Command::new(bin.join("node.exe"));
            npm.arg(executable);
            npm
        } else {
            Command::new(executable)
        };
        let exit = command.args(args).status()?;
        Ok(exit.code().unwrap_or(1))
    }
}

#[cfg(all(test, unix))]
#[test]
fn package_tasks_use_the_resolved_executable_and_literal_arguments() {
    let resolved = crate::environment::Resolved {
        manager: "npm",
        executable: "/test tools/npm".into(),
        path: "/test tools:/bin".into(),
        source: crate::environment::Mode::Shell,
    };
    let name = "dev $(echo bad) 'quoted'";
    let key = Key("/project".into(), Task::Script(name.into()));
    let (exe, args) = command(&key, &resolved).unwrap();
    assert_eq!(exe, "/test tools/npm");
    assert_eq!(args, ["run", name]);
    let install = Key(key.0, Task::Install);
    assert_eq!(command(&install, &resolved).unwrap().1, ["install"]);
}

#[cfg(all(test, unix))]
mod process_tests {
    use super::*;
    use futures_lite::future::{block_on, poll_once, yield_now};
    use std::{os::unix::process::CommandExt, pin::pin, process::Command, time::Instant};

    #[test]
    fn missing_completion_after_reaping_does_not_block_quit() {
        let mut child = Command::new("true").spawn().unwrap();
        let process = Process::new(child.id());
        child.wait().unwrap();
        let (_tx, rx) = async_channel::bounded(2);
        process.kill().unwrap();
        let mut wait = pin!(process.wait_for_exit(rx, |_| yield_now()));
        assert_eq!(block_on(poll_once(&mut wait)), None);
        assert_eq!(block_on(poll_once(&mut wait)), None);
        assert_eq!(block_on(poll_once(&mut wait)), Some(None));
    }

    #[test]
    fn detects_unreaped_exit_without_stealing_the_terminal_status() {
        let mut child = Command::new("sh").args(["-c", "exit 7"]).spawn().unwrap();
        let process = Process::new(child.id());
        let start = Instant::now();
        while !process.exited().unwrap() {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        process.kill().unwrap();
        let (tx, rx) = async_channel::bounded(2);
        let mut wait = pin!(process.wait_for_exit(rx, |_| yield_now()));
        assert_eq!(block_on(poll_once(&mut wait)), None);
        assert_eq!(block_on(poll_once(&mut wait)), None);
        // The PTY reaps the child and delivers its status during the grace period.
        let status = child.wait().unwrap();
        assert_eq!(status.code(), Some(7));
        tx.try_send(Some(status)).unwrap();
        assert_eq!(block_on(poll_once(&mut wait)), Some(Some(status)));
    }

    #[test]
    fn live_process_group_needs_a_real_exit() {
        let mut child = Command::new("sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .unwrap();
        let process = Process::new(child.id());
        let (_tx, rx) = async_channel::bounded(2);
        let mut wait = pin!(process.wait_for_exit(rx, |_| yield_now()));
        for _ in 0..4 {
            assert_eq!(block_on(poll_once(&mut wait)), None);
        }
        process.kill().unwrap();
        assert!(!child.wait().unwrap().success());
        process.kill().unwrap();
    }
}
