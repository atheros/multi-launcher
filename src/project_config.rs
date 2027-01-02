//! Guard edits to project files shared with other tools.
use crate::{package, tr};
use anyhow::{Result, ensure};
use std::{fs, io::Write, path::Path};

pub fn read_file(path: &Path) -> Result<Option<String>> {
    match path.symlink_metadata() {
        Ok(m) => ensure!(
            m.is_file() && m.len() <= 256 * 1024,
            tr("Expected a regular configuration file up to 256 KiB")
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    Ok(Some(fs::read_to_string(path)?))
}

pub fn write_file(
    path: &Path,
    body: &str,
    exists: bool,
    unchanged: impl FnOnce() -> Result<bool>,
) -> Result<()> {
    ensure!(
        body.len() <= 256 * 1024,
        tr("Configuration exceeds 256 KiB")
    );
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    temp.write_all(body.as_bytes())?;
    ensure!(unchanged()?, tr("Configuration changed. Reopen this form."));
    if exists {
        let perms = path.symlink_metadata()?.permissions();
        ensure!(!perms.readonly(), tr("File is read-only"));
        temp.as_file().set_permissions(perms)?;
        temp.persist(path)?;
    } else {
        temp.persist_noclobber(path)?;
    }
    Ok(())
}

pub const RUNNER_FILE: &str = ".multi-runner.json";

pub struct RunnerConfig {
    raw: Option<String>,
    fields: serde_json::Map<String, serde_json::Value>,
}

impl RunnerConfig {
    pub fn load(dir: &Path) -> Result<Self> {
        let raw = read_file(&dir.join(RUNNER_FILE))?;
        let fields = raw
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or_default();
        Ok(Self { raw, fields })
    }

    pub fn default_runner(&self) -> Option<&str> {
        self.fields.get("defaultRunner")?.as_str()
    }

    pub fn save(&self, dir: &Path, manager: &str, name: &str, command: &str) -> Result<()> {
        // Recheck the script the user reviewed, even if its name still exists.
        let current = package::load(dir)?;
        let task = package::Task::Script(name.to_owned());
        ensure!(
            current.manager == manager
                && current
                    .tasks
                    .iter()
                    .any(|(t, c)| *t == task && c == command),
            tr("Configuration changed. Reopen this form.")
        );
        let path = dir.join(RUNNER_FILE);
        let mut fields = self.fields.clone();
        fields.insert("defaultRunner".into(), name.into());
        let body = serde_json::to_string_pretty(&fields)? + "\n";
        write_file(&path, &body, self.raw.is_some(), || {
            Ok(self.raw == read_file(&path)?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{"packageManager":"npm@10","scripts":{"dev":"vite","build":"vite build"}}"#,
        )
        .unwrap();
        dir
    }

    #[test]
    fn runner_is_scoped_to_its_project_and_preserves_other_settings() {
        let dir = project();
        let root = dir.path();
        let config = RunnerConfig::load(root).unwrap();
        assert_eq!(config.default_runner(), None);
        assert!(!root.join(RUNNER_FILE).exists());
        config.save(root, "npm", "dev", "vite").unwrap();
        assert_eq!(
            RunnerConfig::load(root).unwrap().default_runner(),
            Some("dev")
        );
        let child = root.join("web");
        fs::create_dir(&child).unwrap();
        assert_eq!(RunnerConfig::load(&child).unwrap().default_runner(), None);

        fs::write(
            root.join(RUNNER_FILE),
            r#"{"defaultRunner":"dev","tools":{"editor":"vim"}}"#,
        )
        .unwrap();
        RunnerConfig::load(root)
            .unwrap()
            .save(root, "npm", "build", "vite build")
            .unwrap();
        let updated = RunnerConfig::load(root).unwrap();
        assert_eq!(updated.default_runner(), Some("build"));
        assert_eq!(updated.fields["tools"], json!({"editor":"vim"}));
    }

    #[test]
    fn stale_choices_do_not_overwrite_files() {
        let dir = project();
        let root = dir.path();
        let config = RunnerConfig::load(root).unwrap();
        assert!(config.save(root, "npm", "dev", "other command").is_err());
        assert!(config.save(root, "npm", "install", "npm install").is_err());
        assert!(config.save(root, "bun", "dev", "vite").is_err());
        let file = root.join(RUNNER_FILE);
        assert!(!file.exists());
        fs::write(&file, "{}").unwrap();
        assert!(config.save(root, "npm", "dev", "vite").is_err());
        let existing = RunnerConfig::load(root).unwrap();
        fs::write(&file, "{").unwrap();
        assert!(RunnerConfig::load(root).is_err());
        assert!(existing.save(root, "npm", "dev", "vite").is_err());
        assert_eq!(fs::read_to_string(file).unwrap(), "{");
    }
}
