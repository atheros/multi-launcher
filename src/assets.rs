use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

// GPUI Kit's default bundle only includes the icons needed by its own controls.
gpui_kit_assets::icon_assets!(
    WorkspaceIcons,
    [
        Keyboard,
        Pencil,
        Eye,
        FilePlay,
        Files,
        GitCompare,
        GitCommitHorizontal,
        FileCode,
        FileImage,
        FileDiff,
        GitMerge,
        Save,
        Columns2,
        Download,
        Rows2
    ]
);

pub struct LauncherAssets;

impl AssetSource for LauncherAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == "icons/npm.svg" {
            return Ok(Some(Cow::Borrowed(include_bytes!("../assets/npm.svg"))));
        }
        if path == "icons/zzz.svg" {
            return Ok(Some(Cow::Borrowed(include_bytes!("../assets/zzz.svg"))));
        }
        if let Some(svg) = WorkspaceIcons.load(path)? {
            return Ok(Some(svg));
        }
        gpui_kit_assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit_assets::Assets.list(path)?;
        paths.extend(WorkspaceIcons.list(path)?);
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::{AssetSource, LauncherAssets};
    use gpui::SvgRenderer;
    use std::sync::Arc;

    #[test]
    fn workspace_icons_render_visible_pixels() {
        let renderer = SvgRenderer::new(Arc::new(LauncherAssets));
        for name in [
            "square-terminal",
            "npm",
            "zzz",
            "keyboard",
            "pencil",
            "eye",
            "file-play",
            "files",
            "git-compare",
            "git-commit-horizontal",
            "panel-left-open",
            "panel-left-close",
            "file-code",
            "file-image",
            "maximize",
            "file-diff",
            "git-merge",
            "save",
            "columns-2",
            "rows-2",
            "download",
        ] {
            let path = format!("icons/{name}.svg");
            let svg = LauncherAssets.load(&path).unwrap().expect(&path);
            let image = renderer.render_single_frame(&svg, 1.0).unwrap();
            assert!(
                image
                    .as_bytes(0)
                    .unwrap()
                    .chunks_exact(4)
                    .any(|pixel| pixel[3] != 0),
                "blank icon: {path}"
            );
        }
    }
}
