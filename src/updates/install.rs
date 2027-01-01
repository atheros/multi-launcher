use super::{RELEASES, curl};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

#[cfg(unix)]
#[path = "install/unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "install/windows.rs"]
pub(super) mod platform;

pub(crate) struct Target {
    path: PathBuf,
    pub(super) asset: String,
}

pub(super) fn target(tag: &str) -> Option<Target> {
    // Only the publishing workflow opts in. A local cargo build --release
    // (even of the same version) must never replace a developer's build.
    if cfg!(debug_assertions) || option_env!("MULTI_LAUNCHER_RELEASE") != Some("1") {
        return None;
    }
    let exe = env::current_exe().ok()?;
    platform::target(exe, tag)
}

pub(crate) struct Download {
    target: Target,
    dir: TempDir,
    checksum: String,
    modified: std::time::SystemTime,
}

fn staging() -> tempfile::Builder<'static, 'static> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(".multi-launcher-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder
}

fn fetch(
    url: &str,
    path: &Path,
    limit: &str,
    progress: &async_channel::Sender<u64>,
    package: bool,
) -> Result<()> {
    let child = curl()?
        .args([
            "--location",
            "--max-redirs",
            "5",
            "--max-time",
            "300",
            "--max-filesize",
            limit,
            "--output",
        ])
        .arg(path)
        .arg(url)
        .spawn()?;
    monitor(child, package.then_some(path), progress)
}

fn monitor(
    mut child: std::process::Child,
    package: Option<&Path>,
    progress: &async_channel::Sender<u64>,
) -> Result<()> {
    // Keep curl writing directly to the staging directory. Sampling the file
    // also lets us stop a stalled transfer when the dialog is dismissed.
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "curl {status}");
            return Ok(());
        }
        let bytes = if let Some(path) = package {
            fs::metadata(path).map_or(0, |file| file.len())
        } else {
            0
        };
        if let Err(async_channel::TrySendError::Closed(_)) = progress.try_send(bytes) {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("download cancelled");
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn checksum(manifest: &str, asset: &str) -> Result<String> {
    let mut matching = manifest.lines().filter_map(|line| {
        let (hash, name) = line.split_once("  ")?;
        (name == asset).then_some(hash)
    });
    let hash = matching.next().context("missing checksum")?;
    ensure!(
        matching.next().is_none()
            && hash.len() == 64
            && hash.bytes().all(|c| c.is_ascii_hexdigit()),
        "invalid checksum"
    );
    Ok(hash.to_ascii_lowercase())
}

fn verify(path: &Path, expected: &str) -> Result<()> {
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    let actual: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    ensure!(actual == expected, "release checksum mismatch");
    Ok(())
}

impl Download {
    pub(super) fn fetch(
        tag: &str,
        target: Target,
        progress: async_channel::Sender<u64>,
    ) -> Result<Self> {
        let modified = fs::metadata(&target.path)?.modified()?;
        let dir = staging().tempdir()?;
        let base = format!("{RELEASES}/download/{tag}");
        let manifest = dir.path().join("SHA256SUMS");
        fetch(
            &format!("{base}/SHA256SUMS"),
            &manifest,
            "65536",
            &progress,
            false,
        )?;
        let checksum = checksum(&fs::read_to_string(manifest)?, &target.asset)?;
        fetch(
            &format!("{base}/{}", target.asset),
            &dir.path().join(&target.asset),
            "536870912",
            &progress,
            true,
        )?;
        Ok(Self {
            target,
            dir,
            checksum,
            modified,
        })
    }

    pub(super) fn install(self) -> Result<()> {
        let file = self.dir.path().join(&self.target.asset);
        verify(&file, &self.checksum)?;
        ensure!(
            fs::metadata(&self.target.path)?.modified()? == self.modified,
            "installation changed during download"
        );
        platform::install(&self.target, &file)
    }
}

fn restart(path: &Path) -> Result<()> {
    let mut command = Command::new(path);
    #[cfg(target_os = "linux")]
    for key in ["APPDIR", "APPIMAGE", "ARGV0", "OWD"] {
        command.env_remove(key);
    }
    command.args(env::args_os().skip(1)).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_builds_do_not_self_update() {
        if cfg!(debug_assertions) || option_env!("MULTI_LAUNCHER_RELEASE") != Some("1") {
            assert!(target("v1.0.0").is_none());
        }
    }

    #[test]
    fn only_a_unique_exact_asset_checksum_is_accepted() {
        let hash = "ab".repeat(32);
        let manifest = format!("{hash}  app.zip\n{hash}  app.zip.other\n");
        assert_eq!(checksum(&manifest, "app.zip").unwrap(), hash);
        assert!(checksum(&manifest, "other").is_err());
        assert!(checksum(&manifest.repeat(2), "app.zip").is_err());
        assert!(checksum("short  app.zip", "app.zip").is_err());
        assert!(checksum(&format!("{}  app.zip", "zz".repeat(32)), "app.zip").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn progress_reports_the_staged_file_and_dismissal_stops_the_child() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("package");
        fs::write(&path, "partial").unwrap();
        let (tx, rx) = async_channel::bounded(1);
        let child = Command::new("sleep").arg("5").spawn().unwrap();
        let worker = std::thread::spawn(move || monitor(child, Some(&path), &tx));
        assert_eq!(rx.recv_blocking().unwrap(), 7);
        drop(rx);
        assert!(worker.join().unwrap().is_err());
    }

    #[test]
    fn corrupted_download_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("asset");
        let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        fs::write(&path, "abc").unwrap();
        verify(&path, hash).unwrap();
        fs::write(&path, "abd").unwrap();
        assert!(verify(&path, hash).is_err());
    }
}
