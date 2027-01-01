use super::*;

#[test]
fn old_workspaces_default_to_auto_and_new_ones_round_trip() {
    let mut workspace: crate::Workspace =
        serde_json::from_str(r#"{"roots":[],"active":[]}"#).unwrap();
    assert_eq!(workspace.package_resolution, Mode::Automatic);
    for mode in Mode::ALL {
        workspace.package_resolution = mode;
        let saved = serde_json::to_string(&workspace).unwrap();
        let restored: crate::Workspace = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored.package_resolution, mode);
    }
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn executable(file: &Path, script: &str) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn fixture(home: &Path) -> Resolver {
        let nvm = home.join(".nvm");
        let shell = home.join("shell");
        let system = home.join("system");
        executable(
            &shell,
            r#"
            echo call >> shell-calls
            echo welcome
            test "$1" = -lic || exit 1
            PATH="$PWD/shell bin:/usr/bin:/bin"
            eval "$2"
            echo goodbye
        "#,
        );
        executable(&home.join("shell bin/npm"), "exit 0");
        executable(&system.join("npm"), "exit 0");
        executable(&home.join(".cargo/bin/cargo"), "echo cargo");
        for version in ["20", "22", "default"] {
            let bin = nvm.join(version);
            executable(&bin.join("node"), &format!("echo v{version}"));
            executable(&bin.join("npm"), r#"node; cargo; printf '%s|%s' "$1" "$2""#);
        }
        fs::write(
            nvm.join("nvm.sh"),
            r#"
            test "$1" = --no-use || return 1
            nvm() {
                test "$1" = use && test "$2" = --silent || return 1
                echo call >> "$NVM_DIR/calls"
                version="${3:-$(cat .nvmrc)}"
                test -x "$NVM_DIR/$version/node" || return 1
                export PATH="$NVM_DIR/$version:$PATH"
            }
        "#,
        )
        .unwrap();
        Resolver {
            home: home.into(),
            system: vec![system],
            shell,
            nvm,
            shell_path: OnceLock::new(),
            versions: Mutex::default(),
        }
    }

    #[test]
    fn auto_prefers_system_then_nvm_default_then_cached_shell() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let mut r = fixture(home);
        let resolve = |r: &Resolver, mode| r.resolve(home, "npm", mode).unwrap();
        assert_eq!(resolve(&r, Mode::Automatic).source, Mode::System);
        assert_eq!(resolve(&r, Mode::Nvm).node_version().unwrap(), "vdefault");
        r.system.clear();
        assert!(r.resolve(home, "npm", Mode::System).is_err());
        assert_eq!(resolve(&r, Mode::Automatic).source, Mode::Nvm);
        assert_eq!(fs::read_to_string(r.nvm.join("calls")).unwrap(), "call\n");
        assert!(!home.join("shell-calls").exists());
        r.nvm = home.join("missing");
        assert!(r.resolve(home, "npm", Mode::Nvm).is_err());
        assert_eq!(resolve(&r, Mode::Automatic).source, Mode::Shell);
        assert_eq!(
            resolve(&r, Mode::Shell).executable.canonicalize().unwrap(),
            home.join("shell bin/npm").canonicalize().unwrap()
        );
        assert_eq!(
            fs::read_to_string(home.join("shell-calls")).unwrap(),
            "call\n"
        );
    }

    #[test]
    fn concurrent_projects_share_one_profile_and_refresh_reloads_it() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let resolver = fixture(home);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    assert_eq!(
                        resolver.resolve(home, "npm", Mode::Shell).unwrap().source,
                        Mode::Shell
                    );
                });
            }
        });
        let calls = home.join("shell-calls");
        assert_eq!(fs::read_to_string(&calls).unwrap(), "call\n");
        fixture(home).resolve(home, "npm", Mode::Shell).unwrap();
        assert_eq!(fs::read_to_string(calls).unwrap(), "call\ncall\n");
    }

    #[test]
    fn nearest_pin_wins_and_edits_removals_and_missing_versions_are_observed() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let r = fixture(home);
        let project = home.join("project with spaces");
        fs::create_dir(&project).unwrap();
        let pin = project.join(".nvmrc");
        fs::write(home.join(".nvmrc"), "20").unwrap();
        let resolve = |mode| r.resolve(&project, "npm", mode);
        for _ in 0..2 {
            assert_eq!(
                resolve(Mode::Automatic).unwrap().node_version().unwrap(),
                "v20"
            );
        }
        assert_eq!(fs::read_to_string(r.nvm.join("calls")).unwrap(), "call\n");
        fs::write(&pin, "22").unwrap();
        assert_eq!(
            resolve(Mode::Automatic).unwrap().node_version().unwrap(),
            "v22"
        );
        fs::write(&pin, "20").unwrap();
        assert_eq!(resolve(Mode::Nvm).unwrap().node_version().unwrap(), "v20");
        fs::write(&pin, "99").unwrap();
        assert!(resolve(Mode::Automatic).is_err());
        assert!(resolve(Mode::Nvm).is_err());
        assert_eq!(resolve(Mode::System).unwrap().source, Mode::System);
        assert_eq!(resolve(Mode::Shell).unwrap().source, Mode::Shell);
        fs::remove_file(&pin).unwrap();
        assert_eq!(
            resolve(Mode::Automatic).unwrap().node_version().unwrap(),
            "v20"
        );
        fs::remove_file(home.join(".nvmrc")).unwrap();
        assert_eq!(resolve(Mode::Automatic).unwrap().source, Mode::System);
    }

    #[test]
    fn shell_only_manager_keeps_the_pinned_node_first() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let r = fixture(home);
        fs::write(home.join(".nvmrc"), "22").unwrap();
        executable(&home.join("shell bin/pnpm"), "node");
        let resolved = r.resolve(home, "pnpm", Mode::Automatic).unwrap();
        assert_eq!(resolved.node_version().as_deref(), Some("v22"));
        assert!(resolved.executable.ends_with("shell bin/pnpm"));
        assert!(r.resolve(home, "pnpm", Mode::Nvm).is_err());
    }

    #[test]
    fn direct_command_preserves_arguments_and_inherits_node_and_cargo() {
        let dir = tempfile::tempdir().unwrap();
        let r = fixture(dir.path());
        let resolved = r.resolve(dir.path(), "npm", Mode::Nvm).unwrap();
        let name = "tauri:dev $(echo bad) 'quoted'";
        let output = Command::new(resolved.executable)
            .current_dir(dir.path())
            .env_clear()
            .env("PATH", resolved.path)
            .args(["run", name])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("vdefault\ncargo\nrun|{name}")
        );
        assert!(!dir.path().join("shell-calls").exists());
    }
}
