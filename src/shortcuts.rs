use super::*;
use menus::Command::{self, *};
use std::collections::BTreeMap;

// Stable IDs keep preferences independent of menu wording, locale and row order.
// An omitted ID uses the default. An explicit null leaves the command unbound.
pub type Overrides = BTreeMap<String, Option<String>>;

const COMMANDS: &[(&str, Command, &str, &str)] = &[
    ("settings", Settings, "Settings", "secondary-,"),
    ("add-folder", Add, "Add Project Folder", "secondary-o"),
    (
        "manage-folders",
        Folders,
        "Manage Project Folders",
        "secondary-shift-o",
    ),
    ("scan", Scan, "Rescan Projects", "secondary-shift-r"),
    ("close", Close, "Close Window", "secondary-w"),
    ("find-project", FindProject, "Find Project", "secondary-p"),
    ("terminals", ShowShells, "Terminals", "secondary-`"),
    (
        "new-terminal",
        NewShell,
        "New Terminal",
        "secondary-shift-`",
    ),
    ("rename-terminal", RenameShell, "Rename terminal", "f2"),
    (
        "find-terminal",
        FindTerminal,
        "Find in Terminal",
        "secondary-f",
    ),
    ("favorites", Tab(Filter::Active), "Favorites", "secondary-1"),
    ("running", Tab(Filter::Running), "Running", "secondary-2"),
    ("all", Tab(Filter::All), "All Projects", "secondary-3"),
    (
        "projects-sidebar",
        Projects,
        "Show Projects Sidebar",
        "secondary-b",
    ),
    (
        "tools-sidebar",
        Tools,
        "Show Tools Sidebar",
        "secondary-shift-b",
    ),
    ("save-file", SaveFile, "Save File", "secondary-s"),
    ("maximize", Maximize, "Maximize Content", "secondary-j"),
    ("zoom-in", Zoom(1), "Zoom In", "secondary-="),
    ("zoom-out", Zoom(-1), "Zoom Out", "secondary--"),
    ("actual-size", Zoom(0), "Actual Size", "secondary-0"),
    ("favorite", Favorite, "Add to Favorites", "secondary-d"),
    ("open-folder", Folder, "Open Folder", "secondary-shift-f"),
    ("refresh", Refresh, "Refresh Scripts", "secondary-r"),
    ("run", Run, "Run Script", "secondary-enter"),
    (
        "restart",
        Restart,
        "Restart Script",
        "secondary-shift-enter",
    ),
    ("stop", Stop, "Stop Script", "secondary-."),
    ("stop-all", StopAll, "Stop All Scripts", "secondary-shift-."),
    ("kill", Kill, "Force Kill Script", "secondary-alt-."),
    #[cfg(target_os = "macos")]
    ("quit", Quit, "Exit", "secondary-q"),
    #[cfg(target_os = "macos")]
    ("hide", Hide, "Hide Multi-Launcher", "secondary-h"),
    #[cfg(target_os = "macos")]
    ("hide-others", HideOthers, "Hide Others", "secondary-alt-h"),
    #[cfg(target_os = "macos")]
    ("minimize", Minimize, "Minimize", "secondary-m"),
    #[cfg(target_os = "macos")]
    (
        "fullscreen",
        FullScreen,
        "Toggle Full Screen",
        "secondary-ctrl-f",
    ),
    #[cfg(not(target_os = "macos"))]
    ("fullscreen", FullScreen, "Toggle Full Screen", "f11"),
    #[cfg(not(target_os = "macos"))]
    ("quit", Quit, "Exit", ""),
    ("flat", Tree(false), "Flat List", ""),
    ("tree", Tree(true), "Tree", ""),
    ("terminal", Terminal, "Open in Terminal", ""),
    ("editor", Editor, "Open in Editor", ""),
    ("copy-path", CopyPath, "Copy Project Path", ""),
    ("copy-repo", CopyRepo, "Copy Repository Path", ""),
    ("github", Github, "Open on GitHub", ""),
    ("copy-url", CopyUrl, "Copy GitHub URL", ""),
    ("shortcuts", Shortcuts, "Keyboard Shortcuts", ""),
    ("help", Help, "Multi-Launcher Help", ""),
    ("setup", Setup, "Setup Wizard…", ""),
    ("updates", Updates, "Check for Updates…", ""),
    ("repository", Repository, "Open GitHub Repository", ""),
    ("issue", Issue, "Report an Issue…", ""),
    ("logs", Logs, "Show Logs", ""),
    ("about", About, "About Multi-Launcher", ""),
    #[cfg(target_os = "macos")]
    ("show-all", ShowAll, "Show All", ""),
    #[cfg(target_os = "macos")]
    ("zoom-window", ZoomWindow, "Zoom", ""),
    #[cfg(target_os = "macos")]
    ("front", Front, "Bring All to Front", ""),
];

pub struct Entry {
    pub id: &'static str,
    action: Command,
    pub title: &'static str,
    pub default: Option<Keystroke>,
    pub key: Option<Keystroke>,
}

pub struct Bindings(Vec<Entry>);

fn valid(key: &Keystroke) -> bool {
    let m = key.modifiers;
    let function_key = key
        .key
        .strip_prefix('f')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n));
    !key.key.is_empty()
        && !key.key.chars().any(char::is_whitespace)
        && !key.is_modifier_key()
        && key.key_char.is_none()
        && (m.control || m.alt || m.platform || function_key)
}

// Windows can report shifted punctuation as the resulting character. Compare
// and display the physical combination GPUI will use when loading the binding.
fn normalized(key: Keystroke, cx: &App) -> Keystroke {
    let mapped = KeybindingKeystroke::new_with_mapper(key, false, cx.keyboard_mapper().as_ref());
    Keystroke {
        modifiers: *mapped.modifiers(),
        key: mapped.key().into(),
        key_char: None,
    }
}

pub fn recorded(key: &Keystroke, cx: &App) -> Option<Keystroke> {
    let key = normalized(key.clone(), cx);
    let os = cx.platform_info().os;
    (valid(&key) && Keystroke::parse_with_os(&key.unparse(os), os).ok().as_ref() == Some(&key))
        .then_some(key)
}

impl Bindings {
    pub fn new(saved: &Overrides, cx: &App) -> Self {
        Self::load(saved, cx.platform_info().os, |key| normalized(key, cx))
    }

    fn load(
        saved: &Overrides,
        os: OperatingSystem,
        normalize: impl Fn(Keystroke) -> Keystroke,
    ) -> Self {
        let mut entries = Self(
            COMMANDS
                .iter()
                .map(|(id, action, title, raw)| {
                    let default = (!raw.is_empty()).then(|| {
                        normalize(Keystroke::parse_with_os(raw, os).expect("valid shortcut"))
                    });
                    Entry {
                        id,
                        action: action.clone(),
                        title,
                        key: default.clone(),
                        default,
                    }
                })
                .collect(),
        );
        for i in 0..entries.0.len() {
            match saved.get(entries.0[i].id) {
                Some(Some(raw)) => {
                    if let Ok(key) = Keystroke::parse_with_os(raw, os)
                        && valid(&key)
                    {
                        entries.assign(i, Some(normalize(key)));
                    }
                }
                Some(None) => entries.assign(i, None),
                None => {}
            }
        }
        entries
    }

    pub fn entries(&self) -> &[Entry] {
        &self.0
    }

    pub fn conflict(&self, index: usize, key: &Keystroke) -> Option<&Entry> {
        self.0
            .iter()
            .enumerate()
            .find(|(i, row)| *i != index && row.key.as_ref() == Some(key))
            .map(|(_, row)| row)
    }

    pub fn assign(&mut self, index: usize, key: Option<Keystroke>) {
        if key.is_some() {
            for row in &mut self.0 {
                if row.key == key {
                    row.key = None;
                }
            }
        }
        self.0[index].key = key;
    }

    pub fn overrides(&self, os: OperatingSystem) -> Overrides {
        self.0
            .iter()
            .filter(|row| row.default != row.key)
            .map(|row| (row.id.into(), row.key.as_ref().map(|k| k.unparse(os))))
            .collect()
    }

    pub fn reset(&mut self) {
        for entry in &mut self.0 {
            entry.key.clone_from(&entry.default);
        }
    }

    pub fn install(&self, cx: &mut App) {
        let mut custom = Vec::new();
        let mut defaults = Vec::new();
        for row in &self.0 {
            let Some(key) = &row.key else { continue };
            let context = (row.action == RenameShell).then(|| {
                KeyBindingContextPredicate::parse("Terminal")
                    .unwrap()
                    .into()
            });
            let binding = KeyBinding::load(
                &key.unparse(cx.platform_info().os),
                Box::new(row.action.clone()),
                context,
                false,
                None,
                cx,
            )
            .expect("validated shortcut");
            if row.key == row.default {
                defaults.push(binding);
            } else {
                custom.push(binding);
            }
        }
        let bindings = merge(&cx.key_bindings().borrow(), custom, defaults);
        cx.clear_key_bindings();
        cx.bind_keys(bindings);
    }
}

// GPUI has no per-action removal. Keep the existing priority of defaults and
// terminal control bytes. New combinations yield to focused widget bindings.
fn merge(map: &Keymap, mut custom: Vec<KeyBinding>, defaults: Vec<KeyBinding>) -> Vec<KeyBinding> {
    custom.extend(
        map.bindings()
            .filter(|b| !b.action().as_any().is::<Command>())
            .cloned(),
    );
    let boundary = custom
        .iter()
        .position(|b| b.action().as_any().is::<menus::ControlByte>())
        .unwrap_or(custom.len());
    custom.splice(boundary..boundary, defaults);
    custom
}

pub fn widget_shortcut(key: &Keystroke, cx: &App) -> bool {
    let mapped =
        KeybindingKeystroke::new_with_mapper(key.clone(), false, cx.keyboard_mapper().as_ref());
    cx.key_bindings()
        .borrow()
        .all_bindings_for_input(std::slice::from_ref(mapped.inner()))
        .iter()
        .any(|binding| !binding.action().as_any().is::<Command>())
}

#[cfg(test)]
mod tests {
    use super::{
        Bindings, COMMANDS,
        Command::{self, *},
        Overrides, merge, valid,
    };
    use crate::{Workspace, menus};
    use gpui::{KeyBinding, KeyContext, Keymap, Keystroke, OperatingSystem};
    use std::collections::HashSet;

    // Match the platform-specific commands compiled into COMMANDS.
    const OS: OperatingSystem = if cfg!(target_os = "macos") {
        OperatingSystem::Mac
    } else if cfg!(target_os = "windows") {
        OperatingSystem::Windows
    } else {
        OperatingSystem::Linux
    };

    fn load(saved: &Overrides) -> Bindings {
        Bindings::load(saved, OS, std::convert::identity)
    }

    fn index(action: Command) -> usize {
        COMMANDS
            .iter()
            .position(|(_, cmd, _, _)| *cmd == action)
            .unwrap()
    }

    #[test]
    fn defaults_use_unique_ids_commands_and_platform_keys() {
        let bindings = load(&Overrides::new());
        let mut ids = HashSet::new();
        let mut keys = HashSet::new();
        for (i, row) in bindings.entries().iter().enumerate() {
            assert!(ids.insert(row.id));
            assert_eq!(i, index(row.action.clone()));
            if let Some(key) = &row.key {
                assert!(valid(key), "invalid shortcut for {}: {key:?}", row.id);
                assert!(
                    keys.insert(key),
                    "duplicate shortcut for {}: {key:?}",
                    row.id
                );
                assert_eq!(
                    Keystroke::parse_with_os(&key.unparse(OS), OS).unwrap(),
                    *key
                );
            }
        }
        let mac = Bindings::load(
            &Overrides::new(),
            OperatingSystem::Mac,
            std::convert::identity,
        );
        assert_eq!(
            mac.0[index(SaveFile)].key,
            Some(Keystroke::parse("cmd-s").unwrap())
        );
        assert_eq!(
            bindings.0[index(RenameShell)].key,
            Some(Keystroke::parse("f2").unwrap())
        );
        assert!(bindings.overrides(OS).is_empty());
    }

    #[test]
    fn reassignment_unbinds_previous_owner_across_workspace_reload_and_reset() {
        let mut workspace: Workspace = serde_json::from_str(r#"{"roots":[],"active":[]}"#).unwrap();
        let mut bindings = load(&workspace.shortcuts);
        let run = index(Run);
        let stop = index(Stop);
        let key = bindings.0[run].key.clone().unwrap();
        assert_eq!(bindings.conflict(stop, &key).unwrap().action, Run);
        assert!(bindings.conflict(run, &key).is_none());
        bindings.assign(stop, Some(key.clone()));
        bindings.assign(index(RenameShell), None);
        workspace.shortcuts = bindings.overrides(OS);
        assert_eq!(workspace.shortcuts["run"], None);
        let expected = if OS == OperatingSystem::Mac {
            "cmd-enter"
        } else {
            "ctrl-enter"
        };
        assert_eq!(workspace.shortcuts["stop"].as_deref(), Some(expected));
        let saved = serde_json::to_string(&workspace).unwrap();
        let restored: Workspace = serde_json::from_str(&saved).unwrap();
        let mut bindings = load(&restored.shortcuts);
        assert_eq!(bindings.0[run].key, None);
        assert_eq!(bindings.0[stop].key, Some(key.clone()));
        assert_eq!(bindings.0[index(RenameShell)].key, None);
        bindings.assign(run, Some(key));
        assert_eq!(bindings.0[stop].key, None);
        bindings.reset();
        assert!(bindings.overrides(OS).is_empty());
    }

    #[test]
    fn invalid_or_typing_shortcuts_do_not_replace_defaults() {
        for raw in [
            "",
            "s",
            "shift-s",
            "enter",
            "ctrl",
            "ctrl-shift",
            "ctrl-a ctrl-b",
            "f25",
        ] {
            let bindings = load(&Overrides::from([("run".into(), Some(raw.into()))]));
            assert!(bindings.overrides(OS).is_empty(), "{raw}");
        }
        let bindings = load(&Overrides::from([("copy-path".into(), Some("F7".into()))]));
        assert_eq!(
            bindings.0[index(CopyPath)].key,
            Some(Keystroke::parse("f7").unwrap())
        );
    }

    #[test]
    fn replacing_commands_preserves_focused_controls_without_stale_bindings() {
        let mut map = Keymap::new(vec![
            KeyBinding::new("ctrl-c", gpui_component::input::Copy, Some("Input")),
            KeyBinding::new("ctrl-p", FindProject, None),
            KeyBinding::new("ctrl-p", menus::ControlByte(16), Some("Terminal")),
        ]);
        for _ in 0..2 {
            map = Keymap::new(merge(
                &map,
                vec![KeyBinding::new("ctrl-c", FindProject, None)],
                vec![KeyBinding::new("ctrl-p", Run, None)],
            ));
            assert_eq!(map.bindings().len(), 4);
            assert_eq!(map.bindings_for_action(&FindProject).count(), 1);
            let first = |key, context| {
                map.bindings_for_input(
                    &[Keystroke::parse(key).unwrap()],
                    &[KeyContext::parse(context).unwrap()],
                )
                .0[0]
                    .clone()
            };
            assert!(
                first("ctrl-p", "Terminal")
                    .action()
                    .partial_eq(&menus::ControlByte(16))
            );
            assert!(first("ctrl-p", "Launcher").action().partial_eq(&Run));
            assert!(
                first("ctrl-c", "Input")
                    .action()
                    .partial_eq(&gpui_component::input::Copy)
            );
            assert!(
                first("ctrl-c", "Launcher")
                    .action()
                    .partial_eq(&FindProject)
            );
        }
    }
}
