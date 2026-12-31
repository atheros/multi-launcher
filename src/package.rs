use crate::tr;
use std::{fs, path::Path};

#[derive(Clone, Debug, Hash, Eq, PartialEq, Ord, PartialOrd)]
pub enum Task {
    Script(String),
    Install,
}

impl std::fmt::Display for Task {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Self::Script(name) => name,
            Self::Install => tr("Install dependencies"),
        })
    }
}

impl Task {
    pub fn command(&self, manager: &str) -> String {
        match self {
            Self::Script(name) => format!("{manager} run {name}"),
            Self::Install => format!("{manager} install"),
        }
    }
}

#[derive(Clone, Default)]
pub struct Package {
    pub manager: &'static str,
    pub tasks: Vec<(Task, String)>,
}

pub fn load(dir: &Path) -> anyhow::Result<Package> {
    let path = dir.join("package.json");
    if !path.exists() {
        return Ok(Package::default());
    }
    let content = fs::read_to_string(path)?;
    let package: serde_json::Value = serde_json::from_str(content.trim_start_matches('\u{feff}'))?;
    let manager = detect(dir, &package);
    let mut tasks: Vec<_> = package["scripts"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((Task::Script(k.clone()), v.as_str()?.to_owned())))
        .collect();
    tasks.push((Task::Install, Task::Install.command(manager)));
    Ok(Package { manager, tasks })
}

// A workspace may declare its package manager only at the repository root.
fn detect(dir: &Path, package: &serde_json::Value) -> &'static str {
    for parent in dir.ancestors() {
        let manifest;
        let value = if parent == dir {
            package
        } else {
            manifest = fs::read_to_string(parent.join("package.json"))
                .ok()
                .and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok())
                .unwrap_or_default();
            &manifest
        };
        if let Some(name) = value["packageManager"]
            .as_str()
            .and_then(|s| s.split('@').next())
            && let Some(manager) = ["yarn", "pnpm", "bun", "npm"]
                .into_iter()
                .find(|m| *m == name)
        {
            return manager;
        }
        for (marker, manager) in [
            ("pnpm-lock.yaml", "pnpm"),
            ("pnpm-workspace.yaml", "pnpm"),
            ("yarn.lock", "yarn"),
            (".yarnrc.yml", "yarn"),
            ("bun.lock", "bun"),
            ("bun.lockb", "bun"),
            ("npm-shrinkwrap.json", "npm"),
            ("package-lock.json", "npm"),
        ] {
            if parent.join(marker).is_file() {
                return manager;
            }
        }
        if parent.join(".git").exists() {
            break;
        }
    }
    "npm"
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn install_is_independent_of_lifecycle_scripts_and_uses_workspace_manager() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let dir = root.join("app");
        fs::create_dir(&dir).unwrap();
        fs::create_dir(root.join(".git")).unwrap();
        assert!(load(&dir).unwrap().tasks.is_empty());
        fs::write(
            dir.join("package.json"),
            r#"{"scripts":{"install":"build"}}"#,
        )
        .unwrap();
        assert_eq!(load(&dir).unwrap().manager, "npm");
        for (file, manager) in [
            ("yarn.lock", "yarn"),
            ("bun.lockb", "bun"),
            ("bun.lock", "bun"),
            ("pnpm-lock.yaml", "pnpm"),
        ] {
            fs::write(root.join(file), "").unwrap();
            assert_eq!(load(&dir).unwrap().manager, manager);
            fs::remove_file(root.join(file)).unwrap();
        }
        fs::write(root.join("package-lock.json"), "").unwrap();
        for version in ["1.22.22", "4.1.0"] {
            fs::write(
                root.join("package.json"),
                format!(r#"{{"packageManager":"yarn@{version}"}}"#),
            )
            .unwrap();
            let p = load(&dir).unwrap();
            assert_eq!(p.tasks[0].0.command(p.manager), "yarn run install");
            assert_eq!(p.tasks[1], (Task::Install, "yarn install".into()));
        }
    }
}
