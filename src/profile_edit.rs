//! Preserve fields outside the form, including partial local overrides.
use crate::profiles::{self, LOCAL, Profile, SHARED};
use crate::tr;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub struct Files {
    pub dir: PathBuf,
    raw: [Option<String>; 2],
    pub docs: [Value; 2],
}
impl Files {
    pub fn read(dir: &Path) -> Result<Self> {
        let raw = [
            profiles::read_file(&dir.join(SHARED))?,
            profiles::read_file(&dir.join(LOCAL))?,
        ];
        let load = |ix: usize| {
            raw[ix]
                .as_deref()
                .map(profiles::parse)
                .transpose()
                .map(|doc| doc.unwrap_or_else(|| json!({"version":1,"terminals":[]})))
        };
        Ok(Self {
            dir: dir.to_owned(),
            docs: [load(0)?, load(1)?],
            raw,
        })
    }
    pub fn entry(&self, local: bool, id: &str) -> Option<&Value> {
        self.docs[local as usize]["terminals"]
            .as_array()?
            .iter()
            .find(|p| p["id"] == id)
    }
    pub fn save(&self, local: bool, old: Option<&str>, value: Option<Value>) -> Result<()> {
        let ix = local as usize;
        let path = self.dir.join(if local { LOCAL } else { SHARED });
        let mut docs = self.docs.clone();
        let rows = docs[ix]["terminals"]
            .as_array_mut()
            .context(tr("Missing terminals"))?;
        let index = old.and_then(|id| rows.iter().position(|v| v["id"] == id));
        match (index, value) {
            (Some(i), Some(v)) => rows[i] = v,
            (Some(i), None) => {
                rows.remove(i);
            }
            (None, Some(v)) => rows.push(v),
            (None, None) => anyhow::bail!(tr("Profile no longer exists")),
        }
        let body = serde_json::to_string_pretty(&docs[ix])? + "\n";
        ensure!(
            body.len() <= 256 * 1024,
            tr("Configuration exceeds 256 KiB")
        );
        profiles::parse(&body)?;
        profiles::merge(&docs[0], &docs[1])?;
        let mut temp = tempfile::NamedTempFile::new_in(&self.dir)?;
        temp.write_all(body.as_bytes())?;
        ensure!(
            self.raw == Self::read(&self.dir)?.raw,
            tr("Configuration changed. Reopen this form.")
        );
        if self.raw[ix].is_some() {
            let perms = path.symlink_metadata()?.permissions();
            ensure!(!perms.readonly(), tr("File is read-only"));
            temp.as_file().set_permissions(perms)?;
            temp.persist(path)?;
        } else {
            temp.persist_noclobber(path)?;
        }
        Ok(())
    }
}

pub fn fields(kind: &str) -> Vec<(&'static str, &'static str)> {
    let mut fields = vec![("id", "ID"), ("name", tr("Name"))];
    match kind {
        "local" => fields.push(("shell", tr("Shell · default or executable"))),
        "ssh" => fields.extend([
            ("host", tr("SSH alias or hostname")),
            ("user", tr("Username")),
            ("port", tr("Port")),
        ]),
        "wsl" => fields.push(("distribution", tr("WSL distribution"))),
        _ => fields.extend([
            ("program", tr("Executable")),
            ("args", tr("Arguments · JSON array")),
        ]),
    }
    fields.extend([
        ("cwd", tr("Working directory")),
        ("environment", tr("Environment")),
    ]);
    if kind != "custom" {
        fields.push(("tmux", tr("tmux · auto, off or session name")));
    }
    fields.push(("platforms", tr("Platforms · comma separated")));
    fields
}
pub fn display(row: &Value, key: &str) -> String {
    match &row[key] {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(v) => if *v { "auto" } else { "off" }.into(),
        Value::Object(v) => v["session"].as_str().unwrap_or_default().into(),
        Value::Array(values) if key == "platforms" => values
            .iter()
            .filter_map(|v| v.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        v => v.to_string(),
    }
}
pub fn change(original: &Value, inputs: Vec<(&str, String)>) -> Result<Value> {
    let mut row = original.clone();
    for (key, value) in inputs {
        let s = value.trim();
        if display(original, key) == s {
            continue;
        }
        if s.is_empty() {
            row.as_object_mut().unwrap().remove(key);
            continue;
        }
        row[key] = match key {
            "tmux" => match s {
                "auto" | "true" => json!(true),
                "off" | "false" => json!(false),
                _ => json!({"session":s}),
            },
            "port" => json!(s.parse::<u16>().context(tr("Enter a valid port"))?),
            "args" => json!(
                serde_json::from_str::<Vec<String>>(s)
                    .context(tr("Use a JSON array of strings for arguments"))?
            ),
            "platforms" => json!(s.split(',').map(str::trim).collect::<Vec<_>>()),
            _ => json!(s),
        };
    }
    Ok(row)
}
pub fn duplicate(profile: &Profile) -> Value {
    let mut copy = serde_json::to_value(profile).unwrap();
    copy.as_object_mut().unwrap().retain(|_, v| !v.is_null());
    copy["id"] = json!(format!("{}-copy", profile.id));
    copy["name"] = json!(format!("{} copy", profile.name));
    if profile.persistent() {
        copy["tmux"] = json!(true);
    }
    copy
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe_profile_edits() {
        let dir = tempfile::tempdir().unwrap();
        let read = || Files::read(dir.path()).unwrap();
        let before = read();
        let profile = json!({"id":"shell","name":"Dev","type":"local"});
        before.save(false, None, Some(profile.clone())).unwrap();
        assert!(before.save(false, None, Some(profile.clone())).is_err());
        assert!(read().save(false, None, Some(profile.clone())).is_err());
        read()
            .save(true, None, Some(json!({"id":"shell","shell":"zsh"})))
            .unwrap();
        let row = change(
            &profile,
            vec![("name", "Updated".into()), ("tmux", "auto".into())],
        )
        .unwrap();
        read().save(false, Some("shell"), Some(row)).unwrap();
        let merged = profiles::Profiles::load(dir.path());
        assert_eq!(merged.entries[0].shell.as_deref(), Some("zsh"));
        assert!(merged.entries[0].persistent());
        assert!(read().save(false, Some("shell"), None).is_err());
        read().save(true, Some("shell"), None).unwrap();
        read().save(false, Some("shell"), None).unwrap();
        assert!(profiles::Profiles::load(dir.path()).entries.is_empty());
    }
}
