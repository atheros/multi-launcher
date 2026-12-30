pub mod association;
pub mod merge;
pub mod preview;
use super::*;
use anyhow::{Result, ensure};
use gpui_component::{
    diff::{DiffFile, DiffMode, DiffState},
    input::EditorState,
};
use merge::{Page, Review};
use preview::Preview;
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Scripts,
    Files,
    Changes,
    Terminals,
}

pub struct Document {
    pub editor: Entity<EditorState>,
    pub markdown: Option<Entity<gpui_component::text::TextViewState>>,
    repo: PathBuf,
    original: String,
    saved: gpui_component::input::Rope,
    job: Option<Task<()>>,
    pub saving: bool,
    pub error: Option<String>,
    pub review: Option<Review>,
    pub manual_only: bool,
    pub dirty: bool,
}

impl Document {
    pub fn cancel_pending_save(&mut self) {
        self.job = None;
        self.saving = false;
    }
}

pub struct Explorer {
    pub mode: Mode,
    project_modes: HashMap<PathBuf, Mode>,
    pub tree: Entity<TreeState>,
    expanded: HashSet<String>,
    pub files_task: Option<Task<()>>,
    pub files_error: Option<String>,
    pub file: Option<String>,
    pub documents: HashMap<PathBuf, Document>,
    pub file_task: Option<Task<()>>,
    pub preview: Option<Preview>,
    pub change: Option<git::Change>,
    pub diff: Option<Entity<DiffState>>,
    pub diff_error: Option<String>,
    pub split: bool,
    patch: String,
    diff_task: Option<Task<()>>,
}

impl Explorer {
    pub fn new(cx: &mut Context<Launcher>) -> Self {
        let tree = cx.new(|cx| TreeState::new(cx));
        cx.subscribe(&tree, |app, _, event: &TreeEvent, cx| match event {
            TreeEvent::Expanded(id) => {
                app.explorer.expanded.insert(id.to_string());
                app.refresh_files(cx);
            }
            TreeEvent::Collapsed(id) => {
                app.explorer.expanded.remove(id.as_ref() as &str);
            }
        })
        .detach();
        cx.observe(&tree, |app, tree, cx| {
            let Some(entry) = tree.read(cx).selected_entry() else {
                return;
            };
            let name = entry.item().id.to_string();
            if !entry.is_folder() && app.explorer.file.as_ref() != Some(&name) {
                app.load_file(name, cx);
            }
        })
        .detach();
        Self {
            mode: Mode::Scripts,
            project_modes: HashMap::new(),
            tree,
            expanded: HashSet::new(),
            files_task: None,
            files_error: None,
            file: None,
            documents: HashMap::new(),
            file_task: None,
            preview: None,
            change: None,
            diff: None,
            diff_error: None,
            split: false,
            patch: String::new(),
            diff_task: None,
        }
    }

    pub fn unsaved(&self) -> Vec<String> {
        self.documents
            .iter()
            .filter(|(_, doc)| doc.dirty)
            .map(|(path, _)| path.display().to_string())
            .collect()
    }
}

// Read only visible directories, even for large ignored build and dependency trees.
// Directory IDs end in '/' so empty directories remain expandable.
fn visible_paths(repo: &Path, expanded: &HashSet<String>) -> Result<Vec<String>> {
    let root = repo.canonicalize()?;
    let mut paths = Vec::new();
    let mut pending = vec![String::new()];
    while let Some(prefix) = pending.pop() {
        let dir = repo.join(&prefix);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) if !prefix.is_empty() => continue,
            Err(e) => return Err(e.into()),
        };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let mut id = format!("{prefix}{name}");
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                id.push('/');
                if expanded.contains(&id)
                    && entry
                        .path()
                        .canonicalize()
                        .is_ok_and(|p| p.starts_with(&root))
                {
                    pending.push(id.clone());
                }
            }
            paths.push(id);
        }
    }
    paths.sort_unstable();
    Ok(paths)
}

fn items(paths: &[String], prefix: &str, expanded: &HashSet<String>) -> Vec<TreeItem> {
    let mut folders = Vec::new();
    let mut files = Vec::new();
    let mut remaining = paths;
    while let Some(path) = remaining.first() {
        let name = &path[prefix.len()..];
        if let Some((folder, _)) = name.split_once('/') {
            let sub = format!("{prefix}{folder}/");
            let n = remaining.partition_point(|p| p.starts_with(&sub));
            folders.push(
                TreeItem::new(sub.clone(), folder.to_owned())
                    .folder(true)
                    .expanded(expanded.contains(&sub))
                    .children(items(&remaining[1..n], &sub, expanded)),
            );
            remaining = &remaining[n..];
        } else {
            files.push(TreeItem::new(path.clone(), name.to_owned()));
            remaining = &remaining[1..];
        }
    }
    folders.extend(files);
    folders
}

const FILE_LIMIT: u64 = 2 * 1024 * 1024;

fn checked_file(repo: &Path, path: &Path) -> Result<fs::File> {
    let rel = path.strip_prefix(repo)?;
    let mut current = repo.to_owned();
    for component in rel.components() {
        ensure!(
            matches!(component, std::path::Component::Normal(_)),
            tr("Invalid file path")
        );
        current.push(component);
        ensure!(
            !current.symlink_metadata()?.is_symlink(),
            tr("Symbolic links cannot be previewed")
        );
    }
    ensure!(
        current.canonicalize()?.starts_with(repo.canonicalize()?),
        tr("Outside the repository")
    );
    ensure!(current.is_file(), tr("Only regular files can be opened"));
    Ok(fs::File::open(current)?)
}

fn source(repo: &Path, path: &Path) -> Result<String> {
    read_text(checked_file(repo, path)?)?.ok_or_else(|| anyhow::anyhow!(tr("Binary file")))
}

fn read_text(file: fs::File) -> Result<Option<String>> {
    let mut bytes = vec![];
    file.take(FILE_LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.contains(&0) || bytes.starts_with(b"%PDF-") {
        return Ok(None);
    }
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        // The size limit can cut off a valid multibyte character.
        Err(e)
            if e.as_bytes().len() as u64 > FILE_LIMIT && e.utf8_error().error_len().is_none() =>
        {
            anyhow::bail!(tr("File exceeds the 2 MiB preview limit"));
        }
        Err(_) => return Ok(None),
    };
    ensure!(
        text.len() as u64 <= FILE_LIMIT,
        tr("File exceeds the 2 MiB preview limit")
    );
    Ok(Some(text))
}

struct Prepared {
    text: String,
    temp: Option<tempfile::NamedTempFile>,
}

impl Prepared {
    fn commit(self, repo: &Path, path: &Path, original: &str) -> Result<String> {
        // Recheck immediately before replacement, including after a slow write.
        ensure!(
            source(repo, path)? == original,
            tr("File changed again · Save to review")
        );
        if let Some(temp) = self.temp {
            temp.persist(path)?;
        }
        Ok(self.text)
    }
}

enum Preflight {
    Ready(Prepared),
    Changed(Box<merge::Comparison>),
}

fn preflight(repo: &Path, path: &Path, original: &str, value: &str) -> Result<Preflight> {
    let disk = source(repo, path)?;
    if disk != original {
        let name = path.file_name().unwrap().to_string_lossy();
        return Ok(Preflight::Changed(Box::new(merge::review(
            &name, original, value, disk,
        )?)));
    }
    Ok(Preflight::Ready(prepare_save(path, original, value)?))
}

fn prepare_save(path: &Path, original: &str, value: &str) -> Result<Prepared> {
    let permissions = path.symlink_metadata()?.permissions();
    ensure!(!permissions.readonly(), tr("File is read-only"));
    let mut text = value.to_owned();
    if original.contains("\r\n") {
        ensure!(
            !original.replace("\r\n", "").contains('\n'),
            tr("Mixed line endings · Use an external editor")
        );
        text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    ensure!(
        text.len() as u64 <= FILE_LIMIT,
        tr("File exceeds the 2 MiB edit limit")
    );
    if text == original {
        return Ok(Prepared { text, temp: None });
    }
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    temp.write_all(text.as_bytes())?;
    temp.as_file().set_permissions(permissions)?;
    Ok(Prepared {
        text,
        temp: Some(temp),
    })
}

impl Launcher {
    pub fn change_project(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        let previous_repo = self.repo().cloned();
        // Packages in one repository share the file tree and diff, but not the active tab.
        let ex = &mut self.explorer;
        if let Some(previous) = self.selected.take() {
            ex.project_modes.insert(previous, ex.mode);
        }
        ex.mode = path
            .as_ref()
            .and_then(|path| ex.project_modes.remove(path))
            .unwrap_or_default();
        self.selected = path;
        if previous_repo.as_ref() != self.repo() || self.selected.is_none() {
            self.reset_repository_view(cx);
        }
        if self.explorer.mode == Mode::Files {
            self.ensure_files(cx);
        }
    }

    fn reset_repository_view(&mut self, cx: &mut Context<Self>) {
        let ex = &mut self.explorer;
        ex.tree
            .update(cx, |tree, cx| tree.set_items(Vec::new(), cx));
        ex.files_task = None;
        ex.expanded.clear();
        ex.files_error = None;
        ex.file_task = None;
        ex.file = None;
        ex.preview = None;
        ex.documents.retain(|_, d| d.dirty);
        ex.change = None;
        ex.diff = None;
        ex.diff_task = None;
        ex.diff_error = None;
        ex.patch.clear();
    }

    pub fn switch_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.script_view();
        self.explorer.mode = mode;
        self.panels.hide_tools = false;
        match mode {
            Mode::Files => {
                self.refresh_git(Duration::ZERO, cx);
                self.ensure_files(cx);
            }
            Mode::Changes => {
                self.refresh_git(Duration::ZERO, cx);
                if self.detail_task.is_none() {
                    self.sync_change(cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn ensure_files(&mut self, cx: &mut Context<Self>) {
        if self.explorer.files_task.is_none() && self.explorer.tree.read(cx).entry(0).is_none() {
            self.refresh_files(cx);
        }
    }

    pub fn reload_files(&mut self, cx: &mut Context<Self>) {
        self.refresh_git(Duration::ZERO, cx);
        self.refresh_files(cx);
        if let Some(name) = self.explorer.file.clone() {
            self.load_file(name, cx);
        }
    }

    fn refresh_files(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo().cloned() else {
            return;
        };
        self.explorer.files_error = None;
        let expanded = self.explorer.expanded.clone();
        self.explorer.files_task = Some(cx.spawn(async move |this, cx| {
            let files = cx
                .background_spawn(async move { visible_paths(&repo, &expanded) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let ex = &mut app.explorer;
                ex.files_task = None;
                match files {
                    Ok(paths) => {
                        ex.tree.update(cx, |tree, cx| {
                            let selected = tree.selected_entry().map(|e| e.item().id.clone());
                            tree.set_items(items(&paths, "", &ex.expanded), cx);
                            if let Some(id) = selected {
                                tree.set_selected_index(tree.index_of(&id), cx);
                            } else if let Some(file) = &ex.file {
                                let id = SharedString::from(file.clone());
                                tree.reveal_item(&id, ScrollStrategy::Center, cx);
                                tree.set_selected_index(tree.index_of(&id), cx);
                            }
                        });
                    }
                    Err(e) => ex.files_error = Some(e.to_string()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn reveal_file(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = &self.explorer.file {
            let id: SharedString = path.clone().into();
            if self.explorer.tree.read(cx).index_of(&id).is_none() {
                for (i, _) in path.match_indices('/') {
                    self.explorer.expanded.insert(path[..=i].to_owned());
                }
                self.explorer
                    .tree
                    .update(cx, |t, cx| t.set_selected_index(None, cx));
                self.refresh_files(cx);
                return;
            }
            self.explorer.tree.update(cx, |t, cx| {
                t.reveal_item(&id, ScrollStrategy::Center, cx);
                t.set_selected_index(t.index_of(&id), cx);
            });
        }
    }

    pub fn load_file(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(repo) = self.repo().cloned() else {
            return;
        };
        let path = repo.join(&name);
        let ex = &mut self.explorer;
        ex.file = Some(name);
        ex.preview = None;
        ex.file_task = None;
        ex.documents.retain(|_, doc| doc.dirty);
        if !ex.documents.contains_key(&path) {
            ex.file_task = Some(cx.spawn(async move |this, cx| {
                let result = cx
                    .background_spawn(async move { preview::load(&repo, &path) })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    let ex = &mut app.explorer;
                    ex.file_task = None;
                    ex.preview = Some(result.unwrap_or_else(|e| Preview::Error(e.to_string())));
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }

    pub fn open_binary(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(repo) = self.repo().cloned() else {
            return;
        };
        if self.file_path().as_ref() != Some(&path)
            || !matches!(self.explorer.preview, Some(Preview::Binary(status)) if status.can_open())
        {
            return;
        }
        self.explorer.file_task = Some(cx.spawn(async move |this, cx| {
            let target = path.clone();
            let result = cx
                .background_spawn(async move {
                    checked_file(&repo, &target)?;
                    Ok::<_, anyhow::Error>(association::check(&target))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.explorer.file_task = None;
                match result {
                    Ok(status) if status.can_open() => cx.open_with_system(&path),
                    Ok(status) => app.explorer.preview = Some(Preview::Binary(status)),
                    Err(error) => app.explorer.preview = Some(Preview::Error(error.to_string())),
                }
                cx.notify();
            });
        }));
    }

    pub fn prepare_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Preview::Text(text)) = &mut self.explorer.preview else {
            return;
        };
        let original = std::mem::take(text);
        self.explorer.preview = None;
        let Some(path) = self.file_path() else { return };
        let language = path
            .extension()
            .or_else(|| path.file_name())
            .and_then(|v| v.to_str())
            .unwrap_or("text")
            .to_owned();
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .line_number(true)
                .indent_guides(true)
                .folding(true)
                .soft_wrap(true)
                .default_value(original.replace("\r\n", "\n"))
        });
        let key = path.clone();
        cx.subscribe(&editor, move |app, editor, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(doc) = app.explorer.documents.get_mut(&key)
                && doc.editor == editor
            {
                // Dropping the previous job cancels its timer or pending delivery.
                // Workers can only produce a temporary file, never install it.
                doc.cancel_pending_save();
                doc.markdown = None;
                doc.dirty = editor.read(cx).text() != &doc.saved;
                doc.error = None;
                // An older proposal must never replace a newer draft.
                doc.review = None;
                if doc.dirty && !doc.manual_only && !app.workspace.disable_autosave {
                    app.queue_save(key.clone(), false, cx);
                }
                cx.notify();
            }
        })
        .detach();
        self.explorer.documents.insert(
            path,
            Document {
                markdown: None,
                repo: self.repo().unwrap().clone(),
                saved: editor.read(cx).text().clone(),
                job: None,
                saving: false,
                error: None,
                review: None,
                manual_only: false,
                original,
                editor,
                dirty: false,
            },
        );
    }

    pub fn file_path(&self) -> Option<PathBuf> {
        Some(self.repo()?.join(self.explorer.file.as_ref()?))
    }

    pub fn save_document(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.file_path() else { return };
        if self.explorer.mode != Mode::Files
            || self
                .repo()
                .and_then(|r| self.repositories.get(r))
                .is_some_and(|s| s.show)
        {
            return;
        }
        let Some(doc) = self.explorer.documents.get_mut(&path) else {
            return;
        };
        if let Some(review) = &mut doc.review {
            if review.page == Page::Editor {
                review.page = Page::External;
            }
            cx.notify();
            return;
        }
        self.queue_save(path, true, cx);
    }

    pub fn set_autosave(&mut self, enabled: bool, delay: u64, cx: &mut Context<Self>) {
        if self.workspace.disable_autosave != enabled && self.workspace.autosave_delay_ms() == delay
        {
            return;
        }
        self.workspace.disable_autosave = !enabled;
        self.workspace.autosave_delay_ms = Some(delay);
        let mut pending = Vec::new();
        for (path, doc) in &mut self.explorer.documents {
            // Leave manual and already running saves alone.
            if !doc.saving && doc.job.is_some() {
                doc.cancel_pending_save();
                if enabled {
                    pending.push(path.clone());
                }
            }
        }
        for path in pending {
            self.queue_save(path, false, cx);
        }
    }

    fn queue_save(&mut self, path: PathBuf, manual: bool, cx: &mut Context<Self>) {
        let delay = Duration::from_millis(self.workspace.autosave_delay_ms());
        let doc = self.explorer.documents.get_mut(&path).unwrap();
        doc.error = None;
        doc.saving = manual;
        doc.job = Some(cx.spawn(async move |this, cx| {
            if !manual {
                cx.background_executor().timer(delay).await;
            }
            let Ok(Some((repo, base, draft))) = this.update(cx, |app, cx| {
                let doc = app.explorer.documents.get_mut(&path)?;
                if (!manual && (app.workspace.disable_autosave || doc.manual_only || !doc.dirty))
                    || app.quitting
                    || app.quit_dialog.is_some()
                    || doc.editor.read(cx).is_composing()
                {
                    doc.saving = false;
                    cx.notify();
                    return None;
                }
                doc.saving = true;
                cx.notify();
                Some((
                    doc.repo.clone(),
                    doc.original.clone(),
                    doc.editor.read(cx).value(),
                ))
            }) else {
                return;
            };
            let target = path.clone();
            let result = cx
                .background_spawn(async move { preflight(&repo, &target, &base, &draft) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(doc) = app.explorer.documents.get_mut(&path) else {
                    return;
                };
                doc.cancel_pending_save();
                cx.notify();
                if app.quitting
                    || app.quit_dialog.is_some()
                    || (!manual && app.workspace.disable_autosave)
                {
                    return;
                }
                let saved = match result {
                    Ok(Preflight::Changed(comparison)) => {
                        doc.manual_only = true;
                        doc.review = Some(Review::new(*comparison, manual, cx));
                        return;
                    }
                    Ok(Preflight::Ready(prepared)) => {
                        prepared.commit(&doc.repo, &path, &doc.original)
                    }
                    Err(e) => Err(e),
                };
                match saved {
                    Ok(text) => {
                        doc.original = text;
                        doc.saved = doc.editor.read(cx).text().clone();
                        doc.dirty = false;
                        doc.manual_only = false;
                        let repo = doc.repo.clone();
                        if app.repo() == Some(&repo) {
                            if path.file_name().is_some_and(|n| n == "package.json")
                                && path.parent() == app.selected.as_deref()
                            {
                                app.select(app.selected.clone().unwrap(), cx);
                            } else {
                                app.refresh_git(Duration::ZERO, cx);
                            }
                        }
                    }
                    Err(e) => {
                        doc.manual_only = true;
                        doc.error = Some(e.to_string());
                    }
                }
            });
        }));
        cx.notify();
    }

    pub fn review_page(&mut self, page: Page, cx: &mut Context<Self>) {
        let Some(path) = self.file_path() else { return };
        if let Some(review) = self
            .explorer
            .documents
            .get_mut(&path)
            .and_then(|d| d.review.as_mut())
        {
            review.page = page;
            cx.notify();
        }
    }

    pub fn apply_merge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.file_path() else { return };
        let Some(doc) = self.explorer.documents.get_mut(&path) else {
            return;
        };
        let Some(review) = &doc.review else { return };
        let Some(text) = review.result(cx) else {
            return;
        };
        // Apply only to the editor. The next explicit save checks this snapshot again.
        doc.original = doc.review.take().unwrap().disk;
        doc.saved = gpui_component::input::Rope::from(doc.original.replace("\r\n", "\n").as_str());
        doc.manual_only = true;
        doc.editor.update(cx, |editor, cx| {
            editor.replace_all(text, window, cx);
            editor.focus_handle(cx).focus(window, cx);
        });
        doc.dirty = doc.editor.read(cx).text() != &doc.saved;
        cx.notify();
    }

    pub fn sync_change(&mut self, cx: &mut Context<Self>) {
        if self.explorer.mode != Mode::Changes {
            return;
        }
        let changes = self
            .repo()
            .and_then(|r| self.repositories.get(r))
            .and_then(|r| r.summary.as_ref())
            .map(|s| s.changes.as_slice())
            .unwrap_or_default();
        let selected = changes
            .iter()
            .find(|c| Some(*c) == self.explorer.change.as_ref())
            .or_else(|| {
                changes.iter().find(|c| {
                    self.explorer
                        .change
                        .as_ref()
                        .is_some_and(|old| old.path == c.path)
                })
            })
            .or(changes.first())
            .cloned();
        if let Some(change) = selected {
            self.load_change(change, cx);
        } else {
            let ex = &mut self.explorer;
            ex.change = None;
            ex.diff = None;
            ex.diff_task = None;
            ex.patch.clear();
            ex.diff_error = None;
        }
    }

    pub fn load_change(&mut self, change: git::Change, cx: &mut Context<Self>) {
        let Some(repo) = self.repo().cloned() else {
            return;
        };
        let ex = &mut self.explorer;
        if ex.change.as_ref() != Some(&change) {
            ex.diff = None;
            ex.patch.clear();
            ex.diff_error = None;
        }
        ex.change = Some(change.clone());
        ex.diff_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let patch = git::patch(&repo, &change)?;
                    let files =
                        DiffFile::parse(&patch).map_err(|e| anyhow::anyhow!("{}", e.message()))?;
                    ensure!(!files.is_empty(), tr("No patch available"));
                    Ok::<_, anyhow::Error>((patch, files))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let ex = &mut app.explorer;
                ex.diff_task = None;
                match result {
                    Ok((patch, files)) => {
                        ex.diff_error = None;
                        if ex.diff.is_none() || patch != ex.patch {
                            ex.patch = patch;
                            let mode = if ex.split {
                                DiffMode::Split
                            } else {
                                DiffMode::Unified
                            };
                            ex.diff = Some(cx.new(|cx| DiffState::new(files, cx).with_mode(mode)));
                        }
                    }
                    Err(e) => {
                        ex.diff = None;
                        ex.diff_error = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{fs, items, prepare_save, source, visible_paths};

    #[test]
    fn empty_and_hidden_directories_load_on_expansion() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".cache/empty")).unwrap();
        fs::write(root.join(".cache/output"), "data").unwrap();
        fs::write(root.join("file"), "").unwrap();
        let mut expanded = std::collections::HashSet::new();
        assert_eq!(visible_paths(root, &expanded).unwrap(), [".cache/", "file"]);
        expanded.insert(".cache/".to_owned());
        let tree = items(&visible_paths(root, &expanded).unwrap(), "", &expanded);
        assert!(tree[0].is_expanded());
        assert!(tree[0].children[0].is_folder());
        assert_eq!(tree[0].children[1].id, ".cache/output");
        assert!(!tree[1].is_folder());
    }

    #[test]
    fn guarded_save_preserves_crlf_and_external_changes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("demo.ts");
        fs::write(&file, "first\r\n").unwrap();
        let before = source(dir.path(), &file).unwrap();
        let after = prepare_save(&file, &before, "edited\n")
            .unwrap()
            .commit(dir.path(), &file, &before)
            .unwrap();
        assert_eq!(after, "edited\r\n");
        assert_eq!(fs::read_to_string(&file).unwrap(), after);
        fs::write(&file, "external").unwrap();
        assert!(
            prepare_save(&file, &after, "overwrite")
                .unwrap()
                .commit(dir.path(), &file, &after)
                .is_err()
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), "external");
        fs::write(&file, b"a\0b").unwrap();
        assert!(source(dir.path(), &file).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn file_preview_rejects_linked_directories() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("code"), "test").unwrap();
        std::os::unix::fs::symlink(&sub, dir.path().join("link")).unwrap();
        assert!(source(dir.path(), &dir.path().join("link/code")).is_err());
    }
}
