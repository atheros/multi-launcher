use super::*;
use crate::explorer::preview;
use gpui_component::{
    Selectable,
    button::ButtonGroup,
    text::{TextView, TextViewState},
};
use gpui_kit_assets::IconName as KitIcon;
use std::{path::Path, sync::Arc};

pub(super) fn supported(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "md" | "markdown" | "mdown" | "mkd" | "mkdn"
            )
        })
}

pub(super) fn switch(preview: bool, cx: &mut Context<Launcher>) -> ButtonGroup {
    ButtonGroup::new("markdown-mode")
        .small()
        .child(
            Button::new("edit")
                .icon(KitIcon::Pencil)
                .tooltip(tr("Edit"))
                .accessibility_label(tr("Edit"))
                .selected(!preview),
        )
        .child(
            Button::new("preview")
                .icon(KitIcon::Eye)
                .tooltip(tr("Preview"))
                .accessibility_label(tr("Preview"))
                .selected(preview),
        )
        .on_click(cx.listener(|app, selection: &Vec<usize>, window, cx| {
            let Some(path) = app.file_path() else { return };
            let Some(doc) = app.explorer.documents.get_mut(&path) else {
                return;
            };
            if selection.contains(&1) {
                if doc.markdown.is_none() {
                    let draft = doc.editor.read(cx).value();
                    doc.markdown = Some(cx.new(|cx| TextViewState::markdown(&draft, cx)));
                }
            } else {
                doc.markdown = None;
                doc.editor.read(cx).focus_handle(cx).focus(window, cx);
            }
            cx.notify();
        }))
}

// Keep image resolution local. A relative path can go up to the repository root.
fn image_path(file: &str, url: &str) -> Option<PathBuf> {
    let url = url.split(['?', '#']).next()?;
    if url.is_empty() || url.starts_with('/') || url.contains([':', '\\']) {
        return None;
    }
    let mut path = Path::new(file).parent()?.to_owned();
    for part in url.split('/') {
        match part {
            "" | "." => (),
            ".." => {
                path.pop().then_some(())?;
            }
            name => path.push(name),
        }
    }
    preview::image_format(&path)?;
    Some(path)
}

struct MarkdownImage;

impl Asset for MarkdownImage {
    type Source = (PathBuf, PathBuf);
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(
        (repo, path): Self::Source,
        _: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        async move { preview::local_image(&repo, &repo.join(path)).map_err(Into::into) }
    }
}

pub(super) fn view(state: &Entity<TextViewState>, repo: &Path, file: &str) -> TextView {
    let repo = repo.to_owned();
    let file = file.to_owned();
    TextView::new(state)
        .size_full()
        .scrollable(true)
        .link(|link, _| {
            (link.url.starts_with("https://") || link.url.starts_with("http://"))
                .then(|| link.clone())
        })
        .image_source(move |uri| {
            let source = image_path(&file, uri).map(|path| (repo.clone(), path));
            ImageSource::Custom(Arc::new(move |window, cx| match &source {
                Some(key) => window.use_asset::<MarkdownImage>(key, cx),
                None => Some(Err(ImageCacheError::Asset("Unavailable image".into()))),
            }))
        })
}

#[cfg(test)]
mod tests {
    use super::{image_path, supported};
    use std::path::Path;

    #[test]
    fn preview_is_specific_to_markdown_files() {
        for name in ["README.MD", "notes.markdown", "docs/note.mdown"] {
            assert!(supported(Path::new(name)));
        }
        assert!(!supported(Path::new("notes.md.txt")));
    }

    #[test]
    fn images_stay_local_to_the_repository() {
        let resolve = |url| image_path("docs/README.md", url);
        assert_eq!(
            resolve("../assets/icon.png?v=2").unwrap(),
            Path::new("assets/icon.png")
        );
        for url in [
            "../../outside.png",
            "/tmp/file.png",
            "https://example.com/a.png",
            "file:///tmp/x.png",
            "//server/x.png",
            r"C:\a.png",
            "data:image/png,123",
            "script.js",
        ] {
            assert!(resolve(url).is_none(), "{url}");
        }
    }
}
