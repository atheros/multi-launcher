use super::*;
use std::os::unix::ffi::OsStrExt;

#[cfg(target_os = "macos")]
const EXECUTABLE: &str = "Contents/MacOS/multi-launcher";

#[cfg(target_os = "macos")]
pub(super) fn target(exe: PathBuf, _: &str) -> Option<Target> {
    let app = exe.ancestors().nth(3)?;
    if !cfg!(target_arch = "aarch64") || !app.extension()?.eq("app") || app.join(EXECUTABLE) != exe
    {
        return None;
    }
    Some(Target {
        path: app.to_owned(),
        asset: "Multi-Launcher-macOS-arm64.zip".into(),
    })
}

#[cfg(target_os = "linux")]
pub(super) fn target(exe: PathBuf, tag: &str) -> Option<Target> {
    if !cfg!(target_arch = "x86_64") {
        return None;
    }
    if exe == Path::new("/usr/bin/multi-launcher") {
        let owner = Command::new("/usr/bin/dpkg-query")
            .arg("--search")
            .arg(&exe)
            .output()
            .ok()?;
        if !owner.status.success() || !owner.stdout.starts_with(b"multi-launcher: ") {
            return None;
        }
        let version = tag.strip_prefix('v').unwrap_or(tag);
        return Some(Target {
            path: exe,
            asset: format!("multi-launcher_{version}_amd64.deb"),
        });
    }
    // APPIMAGE can be inherited by unrelated programs. Only replace the
    // outer image when this executable belongs to its mounted AppDir.
    let app = PathBuf::from(env::var_os("APPDIR")?);
    let image = PathBuf::from(env::var_os("APPIMAGE")?);
    appimage(&exe, &app, &image)
}

#[cfg(target_os = "linux")]
fn appimage(exe: &Path, app: &Path, image: &Path) -> Option<Target> {
    let app = app.canonicalize().ok()?;
    let path = image.canonicalize().ok()?;
    if app.join("usr/bin/multi-launcher") != exe || !path.is_file() {
        return None;
    }
    let mut header = [0; 11];
    fs::File::open(&path).ok()?.read_exact(&mut header).ok()?;
    if !header.starts_with(b"\x7fELF") || &header[8..] != b"AI\x02" {
        return None;
    }
    Some(Target {
        path,
        asset: "Multi-Launcher-x86_64.AppImage".into(),
    })
}

#[cfg(target_os = "linux")]
pub(super) fn install(target: &Target, file: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if target.asset.ends_with(".deb") {
        let status = Command::new("/usr/bin/pkexec")
            .args(["/usr/bin/dpkg", "--install"])
            .arg(file)
            .status()?;
        ensure!(status.success(), "dpkg {status}");
        return restart(&target.path);
    }
    let stage =
        staging().tempdir_in(target.path.parent().context("missing AppImage directory")?)?;
    let image = stage.path().join("update.AppImage");
    fs::copy(file, &image)?;
    fs::set_permissions(&image, fs::Permissions::from_mode(0o755))?;
    replace(stage, &image, &target.path, || restart(&target.path))
}

#[cfg(target_os = "macos")]
pub(super) fn install(target: &Target, file: &Path) -> Result<()> {
    let stage = staging().tempdir_in(target.path.parent().context("missing bundle directory")?)?;
    let app = stage.path().join("Multi-Launcher.app");
    let status = Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(file)
        .arg(stage.path())
        .status()?;
    ensure!(
        status.success() && app.join(EXECUTABLE).is_file(),
        "invalid bundle"
    );
    let status = Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(&app)
        .status()?;
    ensure!(status.success(), "invalid code signature");
    replace(stage, &app, &target.path, || {
        restart(&target.path.join(EXECUTABLE))
    })
}

// Exchange on the same filesystem so the original path is always usable.
// On launch failure, swap back before the staging directory is removed.
fn replace(
    stage: TempDir,
    new: &Path,
    current: &Path,
    launch: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let a = std::ffi::CString::new(new.as_os_str().as_bytes())?;
    let b = std::ffi::CString::new(current.as_os_str().as_bytes())?;
    let swap = || {
        // SAFETY: Both absolute, NUL-terminated paths live through the call.
        #[cfg(target_os = "macos")]
        let rc = unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) };
        #[cfg(target_os = "linux")]
        let rc = unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                a.as_ptr(),
                libc::AT_FDCWD,
                b.as_ptr(),
                libc::RENAME_EXCHANGE,
            )
        };
        if rc == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    };
    swap()?;
    if let Err(error) = launch() {
        if let Err(rollback) = swap() {
            let _ = stage.keep();
            return Err(rollback.into());
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn appimage_requires_matching_mount_and_image_header() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let exe = root.join("usr/bin/multi-launcher");
        let image = root.join("My Launcher.AppImage");
        fs::write(&image, b"some other file").unwrap();
        assert!(appimage(&exe, &root, &image).is_none());
        fs::write(&image, b"\x7fELF\x02\x01\x01\x00AI\x02").unwrap();
        assert!(appimage(Path::new("/other"), &root, &image).is_none());
        let target = appimage(&exe, &root, &image).unwrap();
        assert_eq!(target.path, image);
        assert_eq!(target.asset, "Multi-Launcher-x86_64.AppImage");
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn recognizes_renamed_bundles_only() {
        let bundle = Path::new("/Applications/My Launcher.app");
        let install = target(bundle.join(EXECUTABLE), "v1.0.0").unwrap();
        assert_eq!(install.path, bundle);
        assert_eq!(install.asset, "Multi-Launcher-macOS-arm64.zip");
        assert!(target("/tmp/multi-launcher".into(), "v1.0.0").is_none());
    }

    #[test]
    fn swap_reverts_on_failed_launch() {
        let dir = tempfile::tempdir().unwrap();
        let current = dir.path().join("Original name");
        fs::write(&current, "old").unwrap();
        for fail in [true, false] {
            let stage = tempfile::tempdir_in(dir.path()).unwrap();
            let new = stage.path().join("replacement");
            fs::write(&new, "new").unwrap();
            let result = replace(stage, &new, &current, || {
                assert_eq!(fs::read_to_string(&current)?, "new");
                ensure!(!fail, "launch failed");
                Ok(())
            });
            assert_eq!(result.is_err(), fail);
            assert_eq!(
                fs::read_to_string(&current).unwrap(),
                if fail { "old" } else { "new" }
            );
        }
    }
}
