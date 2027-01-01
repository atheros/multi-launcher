use super::*;
use std::os::windows::process::CommandExt;

const SETUP: &str = "Multi-Launcher-Windows-x64-Setup.exe";
const PORTABLE: &str = "Multi-Launcher-Windows-x64.zip";

pub(super) fn target(path: PathBuf, _: &str) -> Option<Target> {
    if !cfg!(target_arch = "x86_64") {
        return None;
    }
    // Inno Setup records the user's actual installation directory, including
    // custom paths. A portable copy can coexist with that installation.
    let installed = windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\atheros.multi-launcher_is1")
        .and_then(|key| key.get_string("InstallLocation"))
        .ok()
        .map(|dir| PathBuf::from(dir).join("multi-launcher.exe"));
    let exe = path.canonicalize().ok()?;
    let asset = if installed.and_then(|p| p.canonicalize().ok()) == Some(exe) {
        SETUP
    } else {
        PORTABLE
    };
    Some(Target {
        path,
        asset: asset.into(),
    })
}

pub(crate) fn system(program: &str) -> std::io::Result<Command> {
    let root = env::var_os("SystemRoot").ok_or(std::io::ErrorKind::NotFound)?;
    let mut command = Command::new(PathBuf::from(root).join("System32").join(program));
    command.creation_flags(0x08000000);
    Ok(command)
}

pub(super) fn install(target: &Target, file: &Path) -> Result<()> {
    apply(target, file, restart)
}

fn apply(target: &Target, file: &Path, launch: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let path = &target.path;
    let parent = path.parent().context("missing installation directory")?;
    let stage = staging().tempdir_in(parent)?;
    let setup = target.asset == SETUP;
    let extracted = stage.path().join("multi-launcher.exe");
    if !setup {
        let status = system("tar.exe")?
            .arg("-xf")
            .arg(file)
            .arg("-C")
            .arg(stage.path())
            .arg("multi-launcher.exe")
            .status()?;
        ensure!(
            status.success() && extracted.is_file(),
            "could not extract executable"
        );
    }

    // Windows allows renaming a running executable, but locks its contents
    // until exit. Keep the old image available for rollback until launch.
    replace(path, stage, || {
        if setup {
            let mut dir = std::ffi::OsString::from("/DIR=");
            dir.push(parent);
            let status = Command::new(file)
                .args([
                    "/VERYSILENT",
                    "/SUPPRESSMSGBOXES",
                    "/NORESTART",
                    "/NOCLOSEAPPLICATIONS",
                ])
                .arg(dir)
                .status()?;
            ensure!(status.success(), "setup {status}");
        } else {
            fs::rename(&extracted, path)?;
        }
        launch(path)
    })
}

fn replace(path: &Path, stage: TempDir, apply: impl FnOnce() -> Result<()>) -> Result<()> {
    let backup = stage.path().join("previous.exe");
    fs::rename(path, &backup)?;
    if let Err(error) = apply() {
        if let Err(rollback) = fs::rename(&backup, path) {
            let _ = stage.keep();
            return Err(rollback).with_context(|| format!("Backup: {}", backup.display()));
        }
        return Err(error);
    }

    // Only the old image remains locked. Pass its exact path as data and
    // never recursively remove an installation directory.
    if fs::remove_file(&backup).is_err()
        && let Ok(mut cleanup) = system(r"WindowsPowerShell\v1.0\powershell.exe")
    {
        let _ = cleanup
            .env("ML_OLD_IMAGE", &backup)
            .env("ML_PID", std::process::id().to_string())
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                r"
                Wait-Process -Id $env:ML_PID -Timeout 60 -ErrorAction SilentlyContinue
                Remove-Item -LiteralPath $env:ML_OLD_IMAGE
                [IO.Directory]::Delete([IO.Path]::GetDirectoryName($env:ML_OLD_IMAGE))
            ",
            ])
            .spawn();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_launch_restores_running_binary() {
        use std::process::Stdio;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Multi Launcher.exe");
        let cmd = system("cmd.exe").unwrap();
        fs::copy(cmd.get_program(), &path).unwrap();
        let mut running = Command::new(&path)
            .args(["/D", "/Q"])
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let stage = staging().tempdir_in(dir.path()).unwrap();
        let result = replace(&path, stage, || {
            assert!(running.try_wait()?.is_none());
            fs::write(&path, "replacement")?;
            anyhow::bail!("launch failed")
        });
        running.wait().unwrap();
        assert_eq!(result.unwrap_err().to_string(), "launch failed");
        assert_eq!(
            fs::read(path).unwrap(),
            fs::read(cmd.get_program()).unwrap()
        );
    }

    #[test]
    fn portable_zip_replaces_only_the_running_copy() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("renamed launcher.exe");
        fs::write(&exe, "original").unwrap();
        let target = target(exe.clone(), "v1.0.0").unwrap();
        assert_eq!(target.asset, PORTABLE);
        let source = dir.path().join("multi-launcher.exe");
        fs::write(&source, "replacement").unwrap();
        let archive = dir.path().join(PORTABLE);
        assert!(
            system("tar.exe")
                .unwrap()
                .current_dir(dir.path())
                .args(["-acf", PORTABLE, "multi-launcher.exe"])
                .status()
                .unwrap()
                .success()
        );
        fs::write(&source, "other copy").unwrap();
        apply(&target, &archive, |path| {
            assert_eq!(path, exe);
            assert_eq!(fs::read_to_string(path)?, "replacement");
            Ok(())
        })
        .unwrap();
        assert_eq!(fs::read_to_string(source).unwrap(), "other copy");
    }
}
