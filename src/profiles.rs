//! Only the selected project's two files participate. No discovery-time execution.
use crate::terminals::{Launch, executable};
use crate::tr;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

pub const SHARED: &str = ".multi-launcher.json";
pub const LOCAL: &str = ".multi-launcher.local.json";
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Tmux {
    Enabled(bool),
    Named { session: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub shell: Option<String>,
    pub distribution: Option<String>,
    pub host: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub cwd: Option<String>,
    pub environment: Option<String>,
    pub tmux: Option<Tmux>,
    pub platforms: Option<Vec<String>>,
    pub program: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Default, Clone)]
pub struct Profiles {
    pub entries: Vec<Profile>,
    pub error: Option<String>,
}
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
pub fn parse(raw: &str) -> Result<Value> {
    let doc: Value = serde_json::from_str(raw)?;
    ensure!(doc["version"] == 1, tr("Expected version 1"));
    let mut ids = HashSet::new();
    for p in doc["terminals"]
        .as_array()
        .context(tr("Expected terminals array"))?
    {
        let id = p["id"].as_str().context(tr("Missing profile id"))?;
        ensure!(
            identifier(id) && ids.insert(id),
            "{} {id:?}",
            tr("Invalid or duplicate terminal id")
        );
    }
    Ok(doc)
}
fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && !s.starts_with('-')
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
}
pub fn merge(shared: &Value, local: &Value) -> Result<Vec<Profile>> {
    let mut rows = shared["terminals"].as_array().cloned().unwrap_or_default();
    for entry in local["terminals"].as_array().into_iter().flatten() {
        if let Some(base) = rows.iter_mut().find(|row| row["id"] == entry["id"]) {
            base.as_object_mut()
                .context(tr("Expected profile object"))?
                .extend(entry.as_object().context(tr("Expected override"))?.clone());
        } else {
            rows.push(entry.clone());
        }
    }
    rows.into_iter()
        .map(|row| {
            let profile: Profile = serde_json::from_value(row.clone())
                .with_context(|| format!("{} {}", tr("Profile"), row["id"]))?;
            profile.validate()?;
            Ok(profile)
        })
        .collect()
}
pub fn document(dir: &Path, file: &str) -> Result<Value> {
    read_file(&dir.join(file))?
        .as_deref()
        .map(parse)
        .transpose()
        .map(|v| v.unwrap_or_else(|| serde_json::json!({"version":1,"terminals":[]})))
        .with_context(|| file.to_string())
}
impl Profiles {
    pub fn load(dir: &Path) -> Self {
        let read = || merge(&document(dir, SHARED)?, &document(dir, LOCAL)?);
        match read() {
            Ok(entries) => Self {
                entries,
                error: None,
            },
            Err(e) => Self {
                error: Some(format!("{e:#}")),
                ..Default::default()
            },
        }
    }
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}
fn resolve(program: &str) -> Result<PathBuf> {
    executable(program).with_context(|| format!("{} · {program}", tr("Program not found")))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Open,
    Plain,
    Kill,
}

impl Profile {
    pub fn supported(&self) -> bool {
        self.platforms
            .as_ref()
            .is_none_or(|p| p.iter().any(|os| os == std::env::consts::OS))
            && (self.kind != "wsl" || cfg!(windows))
    }
    pub fn persistent(&self) -> bool {
        matches!(self.tmux, Some(Tmux::Enabled(true) | Tmux::Named { .. }))
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            identifier(&self.id)
                && !self.name.trim().is_empty()
                && !self.name.contains(char::is_control),
            tr("Invalid terminal name or id")
        );
        for s in [
            &self.shell,
            &self.host,
            &self.user,
            &self.environment,
            &self.cwd,
            &self.program,
            &self.distribution,
        ]
        .into_iter()
        .flatten()
        {
            ensure!(
                !s.is_empty() && !s.contains(char::is_control),
                "{} · {}",
                tr("Invalid value"),
                self.id
            );
        }
        ensure!(
            self.args.iter().all(|s| !s.contains('\0')),
            tr("Invalid argument")
        );
        if let Some(Tmux::Named { session }) = &self.tmux {
            ensure!(
                identifier(session),
                "{} · {}",
                tr("Invalid tmux name"),
                self.id
            );
        }
        if self.persistent() {
            ensure!(
                !self.cwd.as_ref().is_some_and(|s| s.contains('#')),
                tr("tmux directories cannot contain format tokens")
            );
        }
        if let Some(platforms) = &self.platforms {
            ensure!(
                !platforms.is_empty()
                    && platforms
                        .iter()
                        .all(|p| matches!(p.as_str(), "macos" | "windows" | "linux")),
                tr("Platforms must be macos, linux or windows")
            );
        }
        match self.kind.as_str() {
            "local" => {}
            "wsl" => ensure!(
                self.distribution
                    .as_ref()
                    .is_some_and(|d| !d.starts_with('-')),
                tr("Expected a WSL distribution")
            ),
            "ssh" => {
                let host = self.host.as_deref().context(tr("Missing SSH host"))?;
                ensure!(
                    !host.starts_with('-')
                        && host
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"._-:".contains(&c)),
                    tr("Invalid SSH host or alias")
                );
                if let Some(user) = &self.user {
                    ensure!(
                        !user.starts_with('-')
                            && user
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)),
                        tr("Invalid SSH user")
                    );
                }
                ensure!(self.port != Some(0), tr("Invalid port"));
                ensure!(
                    self.cwd.as_ref().is_none_or(|p| p.starts_with('/')),
                    tr("Use an absolute remote directory")
                );
            }
            "custom" => ensure!(
                self.program.is_some() && !self.persistent(),
                tr("Custom profiles require a program and manage their own tmux")
            ),
            _ => bail!("{} · {}", tr("Unknown profile type"), self.kind),
        }
        Ok(())
    }
    pub fn session(&self, dir: &Path) -> String {
        match &self.tmux {
            Some(Tmux::Named { session }) => session.clone(),
            _ => format!(
                "ml-{}-{}",
                &hex(&Sha256::digest(dir.as_os_str().as_encoded_bytes()))[..12],
                self.id
            ),
        }
    }
    pub fn destination(&self) -> String {
        let user = self
            .user
            .as_ref()
            .map(|u| format!("{u}@"))
            .unwrap_or_default();
        let port = self.port.map(|p| format!(":{p}")).unwrap_or_default();
        format!("{user}{}{port}", self.host.as_deref().unwrap_or_default())
    }
    pub fn plan(&self, dir: &Path, default: &Launch, action: Action) -> Result<Launch> {
        self.validate()?;
        ensure!(self.supported(), tr("Unavailable on this platform"));
        let use_tmux = self.persistent() && action != Action::Plain;
        ensure!(action != Action::Kill || use_tmux, tr("No tmux session"));
        let session = self.session(dir);
        let mut tmux: Vec<String> = if action == Action::Kill {
            vec!["kill-session".into(), "-t".into(), format!("={session}")]
        } else {
            vec![
                "new-session".into(),
                "-A".into(),
                "-s".into(),
                session.clone(),
            ]
        };
        let mut launch = match self.kind.as_str() {
            "ssh" => {
                let mut l = Launch::local(&self.name, resolve("ssh")?);
                l.args.push("-t".into());
                if let Some(port) = self.port {
                    l.args.extend(["-p".into(), port.to_string()]);
                }
                if let Some(user) = &self.user {
                    l.args.extend(["-l".into(), user.clone()]);
                }
                l.args.push(self.host.clone().unwrap());
                if use_tmux {
                    if action != Action::Kill
                        && let Some(cwd) = &self.cwd
                    {
                        tmux.extend(["-c".into(), cwd.clone()]);
                    }
                    l.args.push(format!(
                        "exec tmux {}",
                        tmux.iter().map(|s| quote(s)).collect::<Vec<_>>().join(" ")
                    ));
                } else if let Some(cwd) = &self.cwd {
                    l.args
                        .push(format!("cd {} && exec \"$SHELL\" -l", quote(cwd)));
                }
                l
            }
            "wsl" => {
                let mut l = Launch::local(&self.name, resolve("wsl")?);
                l.args = vec!["--distribution".into(), self.distribution.clone().unwrap()];
                if let Some(cwd) = &self.cwd {
                    if cwd.starts_with('/') {
                        l.args.extend(["--cd".into(), cwd.clone()]);
                    } else {
                        l.cwd = PathBuf::from(cwd);
                    }
                }
                if use_tmux {
                    l.args.extend(["--exec".into(), "tmux".into()]);
                    l.args.extend(tmux);
                }
                l
            }
            "custom" => {
                let program = self.program.as_ref().unwrap();
                let p = if Path::new(program).components().count() > 1 {
                    dir.join(program)
                } else {
                    resolve(program)?
                };
                ensure!(p.is_file(), "{} · {}", tr("Program not found"), p.display());
                let mut l = Launch::local(&self.name, p);
                l.args = self.args.clone();
                l
            }
            _ => {
                let mut shell = match self.shell.as_deref() {
                    Some("default") | None => default.clone(),
                    Some(name) => Launch::local(&self.name, resolve(name)?),
                };
                if use_tmux {
                    ensure!(!cfg!(windows), tr("Use a WSL profile for tmux on Windows"));
                    if action != Action::Kill
                        && self.shell.as_deref().is_some_and(|s| s != "default")
                    {
                        tmux.extend([shell.program, "-i".into()]);
                    }
                    shell = Launch::local(&self.name, resolve("tmux")?);
                    shell.args = tmux;
                }
                shell
            }
        };
        if matches!(self.kind.as_str(), "local" | "custom")
            && let Some(cwd) = &self.cwd
        {
            launch.cwd = PathBuf::from(cwd);
        }
        ensure!(!launch.program.contains('"'), tr("Invalid executable path"));
        launch.name = self.name.clone();
        launch.profile = Some(self.clone());
        if use_tmux {
            launch.session = Some(session);
        }
        launch.kill = action == Action::Kill;
        Ok(launch)
    }
}

pub fn fingerprint(path: &Path, spec: &Launch) -> String {
    let mut hash = Sha256::new();
    hash.update(path.as_os_str().as_encoded_bytes());
    hash.update([0]);
    hash.update(serde_json::to_vec(spec).expect("serializable profile"));
    hex(&hash.finalize())
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn isolated_subprojects_and_overrides() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("infra");
        fs::create_dir(root.path().join(".git")).unwrap();
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join(SHARED),json!({"version":1,"terminals":[{"id":"test","name":"Server","type":"ssh","host":"staging","tmux":true}]}).to_string()).unwrap();
        fs::write(
            dir.join(LOCAL),
            json!({"version":1,"terminals":[{"id":"test","user":"demo"}]}).to_string(),
        )
        .unwrap();
        assert!(
            crate::projects::discover(vec![root.path().to_owned()])
                .projects
                .iter()
                .any(|p| p.path == dir && !p.has_package)
        );
        assert!(Profiles::load(root.path()).entries.is_empty());
        let profiles = Profiles::load(&dir);
        let p = &profiles.entries[0];
        assert_eq!(p.destination(), "demo@staging");
        assert_ne!(p.session(&dir), p.session(root.path()));
        assert!(p.persistent());
        assert!(parse(r#"{"version":1,"terminals":[{"id":"x"},{"id":"x"}]}"#).is_err());
    }
    #[test]
    fn validates_ssh_and_tmux() {
        for (field, val) in [("host", "-V"), ("user", "bad user"), ("cwd", "relative")] {
            let mut row = json!({"name":"SSH","type":"ssh","id":"server","host":"stage"});
            row[field] = json!(val);
            assert!(
                serde_json::from_value::<Profile>(row)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
        assert!(!identifier("test; other"));
        assert!(!identifier("=prod"));
    }
    #[cfg(unix)]
    #[test]
    fn remote_quoting_and_approval_scope() {
        let mut profile:Profile=serde_json::from_value(json!({"name":"SSH","type":"ssh","id":"server","host":"stage","tmux":{"session":"api"},"cwd":"/srv/it's here"})).unwrap();
        let default = Launch::local("bash", "/bin/bash".into());
        let path = Path::new("/test");
        let spec = profile.plan(path, &default, Action::Open).unwrap();
        assert_eq!(
            spec.args.last().unwrap(),
            "exec tmux 'new-session' '-A' '-s' 'api' '-c' '/srv/it'\"'\"'s here'"
        );
        assert_eq!(
            profile
                .plan(path, &default, Action::Kill)
                .unwrap()
                .args
                .last()
                .unwrap(),
            "exec tmux 'kill-session' '-t' '=api'"
        );
        let key = fingerprint(path, &spec);
        assert_ne!(key, fingerprint(Path::new("/other"), &spec));
        profile.port = Some(2222);
        assert_ne!(
            key,
            fingerprint(path, &profile.plan(path, &default, Action::Open).unwrap())
        );
    }
}
