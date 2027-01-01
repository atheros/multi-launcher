use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    env, fs,
    io::{Read, Seek},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Automatic,
    System,
    Shell,
    Nvm,
}

impl Mode {
    pub const ALL: [Self; 4] = [Self::Automatic, Self::System, Self::Shell, Self::Nvm];

    pub fn label(self) -> &'static str {
        match self {
            Self::Automatic => crate::tr("Automatic"),
            Self::System => crate::tr("System PATH"),
            Self::Shell => crate::tr("Shell PATH"),
            Self::Nvm => "NVM",
        }
    }
}

#[derive(Debug)]
pub struct Resolved {
    pub manager: &'static str,
    pub executable: PathBuf,
    pub path: String,
    pub source: Mode,
}

impl Resolved {
    // Only the explicit Settings check needs to run node itself.
    pub fn node_version(&self) -> Option<String> {
        let node = find(&paths(&self.path), "node")?;
        probe(Command::new(node).arg("--version").env("PATH", &self.path))
            .ok()
            .map(|s| s.trim().to_owned())
    }
}

// One cache per launcher session. Replacing the Arc on refresh also isolates
// the new cache from lookups still in flight on background threads.
pub struct Resolver {
    home: PathBuf,
    system: Vec<PathBuf>,
    shell: PathBuf,
    shell_path: OnceLock<Result<Vec<PathBuf>, String>>,
    nvm: PathBuf,
    versions: Mutex<HashMap<Option<PathBuf>, (String, PathBuf)>>,
}

impl Default for Resolver {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_default();
        #[cfg(unix)]
        let shell = env::var_os("SHELL")
            .map(PathBuf::from)
            .filter(|s| s.is_absolute() && s.is_file())
            .unwrap_or_else(|| {
                if cfg!(target_os = "macos") {
                    "/bin/zsh".into()
                } else {
                    "/bin/bash".into()
                }
            });
        #[cfg(windows)]
        let shell =
            crate::terminals::executable("pwsh").unwrap_or_else(|| PathBuf::from("powershell.exe"));
        #[cfg(unix)]
        let nvm = env::var_os("NVM_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".nvm"));
        #[cfg(windows)]
        let nvm = env::var_os("NVM_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData/Roaming/nvm"));
        Self {
            home,
            shell,
            nvm,
            system: paths(&env::var("PATH").unwrap_or_default()),
            shell_path: OnceLock::new(),
            versions: Mutex::default(),
        }
    }
}

fn paths(path: &str) -> Vec<PathBuf> {
    env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .collect()
}

pub(crate) fn find(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    for dir in dirs {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file = dir.join(name);
            if file
                .metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            {
                return Some(file);
            }
        }
        #[cfg(windows)]
        {
            if name == "npm" && dir.join("node.exe").is_file() {
                let cli = dir.join("node_modules/npm/bin/npm-cli.js");
                if cli.is_file() {
                    return Some(cli);
                }
            }
            for ext in ["exe", "cmd", "bat"] {
                let file = dir.join(format!("{name}.{ext}"));
                if file.is_file() {
                    return Some(file);
                }
            }
        }
    }
    None
}

impl Resolver {
    pub fn resolve(&self, project: &Path, manager: &'static str, mode: Mode) -> Result<Resolved> {
        let build = |source, dirs: &[PathBuf]| -> Result<Resolved> {
            let executable = find(dirs, manager)
                .with_context(|| format!("{manager} not found ({})", Mode::label(source)))?;
            let mut dirs = dirs.to_vec();
            if matches!(mode, Mode::Automatic | Mode::Nvm) {
                // A GUI launch can omit rustup as well as Node.
                let cargo = self.home.join(".cargo/bin");
                if cargo.is_absolute() && cargo.is_dir() && !dirs.contains(&cargo) {
                    dirs.push(cargo);
                }
            }
            let path = env::join_paths(dirs)?
                .into_string()
                .map_err(|_| anyhow::anyhow!("Invalid PATH"))?;
            Ok(Resolved {
                manager,
                executable,
                path,
                source,
            })
        };
        let shell = || build(Mode::Shell, self.shell_dirs()?);
        match mode {
            Mode::System => return build(Mode::System, &self.system),
            Mode::Shell => return shell(),
            _ => {}
        }
        let file = project
            .ancestors()
            .map(|d| d.join(".nvmrc"))
            .find(|p| p.is_file());
        #[cfg(unix)]
        let installed = self.nvm.is_absolute() && self.nvm.join("nvm.sh").is_file();
        #[cfg(windows)]
        let installed = self.nvm.is_absolute() && self.nvm.is_dir();
        let nvm = || -> Result<Resolved> {
            ensure!(installed, "NVM not found in {}", self.nvm.display());
            let bin = self.node_dir(file.as_deref())?;
            let mut dirs = vec![bin];
            dirs.extend(self.system.iter().cloned());
            if mode == Mode::Automatic && file.is_some() && find(&dirs, manager).is_none() {
                // A separately installed manager may only be on the shell PATH.
                // Keep the project's Node ahead of the shell's default version.
                dirs.extend_from_slice(self.shell_dirs()?);
            }
            build(Mode::Nvm, &dirs)
        };
        // A failed explicit version selection must never silently use another Node.
        if mode == Mode::Nvm || (installed && file.is_some()) {
            return nvm();
        }
        if let Ok(found) = build(Mode::System, &self.system) {
            return Ok(found);
        }
        if installed && let Ok(found) = nvm() {
            return Ok(found);
        }
        shell()
    }

    fn shell_dirs(&self) -> Result<&[PathBuf]> {
        self.shell_path
            .get_or_init(|| self.read_shell().map_err(|e| format!("{e:#}")))
            .as_deref()
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    fn read_shell(&self) -> Result<Vec<PathBuf>> {
        ensure!(self.home.is_absolute(), "Home directory not found");
        let mut cmd = Command::new(&self.shell);
        cmd.current_dir(&self.home);
        #[cfg(unix)]
        cmd.args(["-lic", r#"printf '\000%s\000' "$PATH""#]);
        #[cfg(windows)]
        cmd.args(["-NoLogo", "-NonInteractive", "-Command",
            "[Console]::OutputEncoding = [Text.UTF8Encoding]::new(); [Console]::Write([char]0 + $env:PATH + [char]0)"]);
        let stdout = probe(&mut cmd).context("Shell PATH")?;
        // Ignore greetings and logout messages from interactive startup files.
        let path = stdout
            .split_once('\0')
            .and_then(|(_, s)| s.split_once('\0'))
            .context("Shell did not return PATH")?
            .0;
        let dirs = paths(path);
        ensure!(!dirs.is_empty(), "Shell PATH is empty");
        Ok(dirs)
    }

    fn node_dir(&self, file: Option<&Path>) -> Result<PathBuf> {
        let key = file.map(Path::to_owned);
        let spec = file
            .map(fs::read_to_string)
            .transpose()?
            .unwrap_or_else(|| "default".into());
        let mut cache = self.versions.lock().unwrap();
        if let Some((old, bin)) = cache.get(&key)
            && old == &spec
            && find(std::slice::from_ref(bin), "node").is_some()
        {
            return Ok(bin.clone());
        }
        let bin = self
            .select_node(file, &spec)
            .with_context(|| format!("NVM · {}", spec.trim()))?;
        ensure!(
            find(std::slice::from_ref(&bin), "node").is_some(),
            "Node missing in {}",
            bin.display()
        );
        cache.insert(key, (spec, bin.clone()));
        Ok(bin)
    }

    #[cfg(unix)]
    fn select_node(&self, file: Option<&Path>, _: &str) -> Result<PathBuf> {
        // NVM handles aliases, LTS names and partial versions. Neither project
        // text nor script arguments are evaluated by this non-login shell.
        let mut cmd = Command::new("/bin/bash");
        cmd.current_dir(file.and_then(Path::parent).unwrap_or(&self.home))
            .env("NVM_DIR", &self.nvm)
            .env_remove("BASH_ENV")
            .args([
                "--noprofile",
                "--norc",
                "-c",
                r#"
                . "$NVM_DIR/nvm.sh" --no-use || exit 1
                nvm use --silent "$@" >/dev/null || exit 1
                command -v node
            "#,
                "multi-launcher",
            ]);
        if file.is_none() {
            cmd.arg("default");
        }
        let output = probe(&mut cmd)
            .context("Could not activate Node. Check the installed NVM versions.")?;
        let node = Path::new(output.trim());
        ensure!(
            node.is_absolute(),
            "NVM did not return an absolute Node path"
        );
        Ok(node.parent().context("Invalid Node path")?.to_owned())
    }

    #[cfg(windows)]
    fn select_node(&self, file: Option<&Path>, spec: &str) -> Result<PathBuf> {
        if file.is_none() {
            return env::var_os("NVM_SYMLINK")
                .map(PathBuf::from)
                .context("NVM_SYMLINK is not set");
        }
        node_version(&self.nvm, spec)
    }
}

// A profile may prompt, print a lot of text, or leave a background job holding
// stdout open. Use a file instead of a pipe and bound the wait for the probe.
fn probe(cmd: &mut Command) -> Result<String> {
    let mut output = tempfile::tempfile()?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(Stdio::null())
        .spawn()?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "Environment check failed ({status})");
            break;
        }
        if started.elapsed() > Duration::from_secs(30) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Environment check timed out");
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    output.rewind()?;
    let mut text = String::new();
    output.take(1024 * 1024).read_to_string(&mut text)?;
    Ok(text)
}

#[cfg(windows)]
fn node_version(home: &std::path::Path, spec: &str) -> anyhow::Result<std::path::PathBuf> {
    let spec = spec.trim().trim_start_matches('v');
    let prefix: Vec<_> = spec
        .split('.')
        .map(str::parse::<u64>)
        .collect::<Result<_, _>>()?;
    std::fs::read_dir(home)?
        .flatten()
        .filter_map(|entry| {
            let v = semver::Version::parse(entry.file_name().to_str()?.strip_prefix('v')?).ok()?;
            ([v.major, v.minor, v.patch].starts_with(&prefix)
                && entry.path().join("node.exe").is_file())
            .then(|| (v, entry.path()))
        })
        .max()
        .map(|(_, p)| p)
        .ok_or_else(|| anyhow::anyhow!("Node {spec} is not installed in {}", home.display()))
}

#[cfg(windows)]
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
