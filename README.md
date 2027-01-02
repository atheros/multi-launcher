# Multi-Launcher

Run package scripts across Git repositories, open project terminals, edit files and review changes in one native desktop app. Switch projects while scripts keep running.

The perfect companion for local, multi-project, agentic development workflow. 


## Package scripts

Double-click a project to start its default script or focus its terminal if it’s already running. The first time, choose a script and select **Save & run**. Multi-Launcher stores the choice in that project’s `.multi-runner.json` as `{ "defaultRunner": "dev" }`. If the script disappears, you can choose another one. Right-click a project and select **Choose default runner…** to change the default without starting it.

Use **Install dependencies** below the package scripts to run the manager's install command. The launcher checks each directory up to the repository root for `packageManager`, then package manager files such as lockfiles. It uses npm by default. Install npm, pnpm, Bun or the appropriate Yarn launcher (Classic or modern) on your PATH. Version selection for Yarn uses your existing launcher and project configuration.

### Finding package managers

Choose **Settings → Environment → Package manager resolution** for all projects. This applies to script runs and dependency installs. Interactive terminals keep their own configuration.

| Mode | How Multi-Launcher finds the executable |
| --- | --- |
| Automatic (default) | Honor the nearest `.nvmrc` when NVM is installed. Otherwise try the app's PATH, the NVM default, then the cached shell PATH. |
| System PATH | Use the PATH inherited when the app started. |
| Shell PATH | Read PATH from an interactive login shell on macOS and Linux, or PowerShell on Windows. The first lookup runs in the background and subsequent launches reuse it. |
| NVM | Use the nearest `.nvmrc` in the project or a parent directory, or the default NVM version when there is no file. |

On macOS and Linux the launcher loads `nvm.sh` from `NVM_DIR` or `~/.nvm` without starting a login shell. On Windows it selects the highest installed numeric match under `NVM_HOME` or uses the active `NVM_SYMLINK` for the default. Install the requested version beforehand. A failed version selection stops the launch. Automatic and NVM modes also include the standard `~/.cargo/bin` directory for Rust tools.

**Refresh environment** clears the session caches and checks the selected project using the mode shown in Settings. It displays the source, Node version and executable path. Use it after changing a shell profile or NVM alias. Changes to `.nvmrc` are detected on the next launch. **Apply** or **Save** makes the mode active for future launches. Running processes keep their environment.

Only run installs and scripts in projects you trust.

## Run from source

Install Git, Node.js with npm, [rustup](https://rustup.rs/) and the platform build tools for GPUI. On Windows, install the MSVC C++ build tools and Windows SDK. Rustup selects the [pinned Rust toolchain](rust-toolchain.toml). The npm scripts call Cargo directly, so you can skip `npm install`.

```sh
git clone git@github.com:atheros/multi-launcher.git
cd multi-launcher
npm run dev
```

- `npm run check` runs the Rust tests, including Git operations in disposable local repositories.
- `npm run build` creates the release executable in `target/release/`. On macOS it also creates `Multi-Launcher.app`.

## Get started

The theme follows your system by default. Choose **Light** or **Dark** in **Settings → Appearance** to override it. You can also change the language there. **Apply** saves changes and keeps Settings open. **Save** also closes the dialog. English is the default. Polish, French, Ukrainian, Spanish, German, Italian, Simplified Chinese, Japanese and Korean are also available. Translations are bundled in `locales/messages.tsv`. Project content, commands and tool output retain their original text.

1. Choose **File → Add Project Folder** and select a folder containing Git repositories. Multi-Launcher finds repositories and nested packages. Use **Rescan Projects** after adding a repository or package.
2. Open **All**, find a project with **Ctrl+P** and star it to keep it in **Favorites**. On macOS use Command in place of Ctrl. **Help → Keyboard Shortcuts** opens the shortcut settings.
3. Select a script to inspect its command. Double-click it or press **Ctrl+Enter** to run it in its package directory. Only run scripts from projects you trust.
4. Use **Run → Running Scripts** to jump to a terminal. **Stop** sends Ctrl+C. **Restart** terminates the managed process tree before relaunching the script.

Red dots mark unseen failures in projects, scripts, terminal sessions and Git output. Viewing the corresponding console in the active window clears its dot. Green dots on the toolbar show what is running.

The first launch wizard suggests the Git repository enclosing the working directory. Add or remove folders there, or skip this step and use the File menu later. Existing workspaces skip setup. Settings, folders, favorites and terminal approvals are stored in `multi-launcher/workspace.json` in your OS configuration directory. To try a folder without saving workspace changes, run `npm run dev -- "/path/to/projects"`. For an isolated debug workspace, set `MULTI_LAUNCHER_DEV_CONFIG` to an empty directory.

Reopen **Help → Setup Wizard** to revisit the walkthrough or update your language and project folders. Changes in the wizard take effect immediately. Existing favorites, scripts and terminal sessions are preserved.

## Keyboard shortcuts

Open **Settings → Keyboard Shortcuts** and search for a command or shortcut. Select its key combination or **Unassigned**, press the new combination, then choose **Assign**. If another launcher command uses the same keys, the dialog names it before you move the shortcut. Press **Esc** to cancel recording. Text fields and terminals keep their own editing and shell shortcuts.

Use the × beside a binding to clear it, the reset arrow to restore its default, or **Reset all** to restore every shortcut. **Apply** or **Save** activates the changes immediately.

## Files and Git

**Files** shows the repository’s files and folders, including hidden, empty and Git-ignored entries. Folders load as you expand them. Added and untracked files are green, modified files are blue and ignored entries are gray. Unchanged files use the default text color. Select a PNG, JPEG, GIF, BMP, WebP or ICO file for a read-only preview. Use the toolbar to fit the image or view it at 1:1, scroll or pinch to zoom, and drag to pan. Enable **Nearest neighbour** to inspect individual pixels. Images are limited to 32 MiB on disk, 8192 pixels per side, 128 MiB of decoded frames and 512 frames.

For other binary files, use **Open with default app**. When the system reports no association or flags the file as executable, use the file manager shortcut instead.

For Markdown files, use the pencil (**Edit**) and eye (**Preview**) icons in the file toolbar. Preview shows your current draft, including unsaved edits. It can display supported images linked by relative paths inside the repository. Remote images stay unloaded.

Select a UTF-8 file up to 2 MiB and type directly in the editor. Autosave runs after one idle second by default. In **Settings → Editor**, you can change the delay (100–60,000 ms) or disable autosave. If another tool changes the file, autosave pauses. Use **Review** to compare versions, **Merge** to reconcile your draft with the file on disk, then **Apply** and **Save**. Resolve Git conflicts separately in your editor or terminal.

**Changes** shows unified or side-by-side diffs. Checking a file or group stages it immediately. A dash means some changes are staged. **Commit** records all staged changes in the repository, including changes in sibling packages. **Commit and push** sends all outgoing commits on the branch. If the push fails, the commit stays local.

Configure an upstream branch and noninteractive Git authentication before using **Pull** or **Push**. Pull only fast-forwards. Use **Fetch** to update the ahead and behind counts.

## Terminals

Choose **View → Terminals** to open a shell in the selected project. Use **+** for another shell or the adjacent menu to choose a shell, add a profile or connect over SSH. Split the view to see two sessions side by side or stacked. **Stop All Scripts** leaves interactive shells running.

To share profiles, save `.multi-launcher.json` in the project directory and choose **Reload profiles**. Profiles apply only to that directory. A profile file also makes a folder inside a repository discoverable without a `package.json`.

```json
{
  "version": 1,
  "terminals": [
    { "id": "local", "name": "Shell", "type": "local", "shell": "default" },
    { "id": "remote", "name": "Remote", "type": "ssh", "host": "example.org", "tmux": true }
  ]
}
```

Replace `example.org` with your SSH host or alias. For persistent sessions, install tmux on the target system. See the [profile schema](multi-launcher.schema.json) for WSL, custom commands and other options.

For personal overrides, add `.multi-launcher.local.json` to the project's `.gitignore` before creating it. Local fields override shared fields with the same profile ID. Keep secrets out of both files and command arguments. Use your OpenSSH configuration for authentication. Review the command and directory before approving a profile.

## Checking for updates

After an in-app update or manual upgrade, official releases show **What’s new** once on the next launch. The notes are bundled with the app and work offline. Multi-Launcher stores the last seen version alongside `workspace.json` so it can include releases you skipped. Fresh installations go straight to setup. Use **Help → What’s new** anytime to read the installed version’s notes.

Use **Help → Check for Updates** to check the latest public GitHub release. The app runs the system `curl` only when you ask. When an update is available, review **What’s new** in the dialog or choose **Open release page** for the full notes and manual downloads.

On supported release builds, finish Git operations, save any edits or commit drafts, stop scripts and close terminals first. Choose **Download update** to watch the transfer or cancel it. The dialog shows a percentage when GitHub provides the package size. When the download finishes, choose **Install and restart**. Closing the dialog discards the download. The app verifies the download against the release’s SHA-256 checksum before installing. If it fails, check **Help → Show Logs**. Builds from source keep the manual update option.

The updater keeps your current installation type and location. Windows supports both the portable ZIP and the per-user installer. The macOS app and Linux AppImage need a writable parent folder. Debian packages use `pkexec` and `dpkg` and require administrator approval.

The [release page](https://github.com/atheros/multi-launcher/releases) lists available downloads. Windows builds are unsigned and the Mac bundle is ad hoc signed. For AppImage, make the downloaded file executable and use a desktop with Vulkan, Fontconfig, Wayland and XKB runtime libraries.

## License

[MIT](LICENSE). See [asset credits](provenance.md) for the application icon and third-party notices.
