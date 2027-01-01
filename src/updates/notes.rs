use super::curl;
use regex::Regex;
use semver::Version;
use serde_json::Value;
use std::sync::LazyLock;

#[derive(Default)]
pub(crate) struct Release {
    pub lines: Vec<Line>,
    pub size: Option<u64>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Line {
    Version(String),
    Heading(String),
    Bullet(String),
    Text(String),
}

// Metadata is optional and only used for display. Never take an asset URL or
// choose a version from this response.
pub(super) fn fetch(tag: &str, asset: Option<&str>) -> Option<Release> {
    let repo = env!("CARGO_PKG_REPOSITORY").strip_prefix("https://github.com/")?;
    let output = curl()
        .ok()?
        .args([
            "--max-time",
            "12",
            "--max-filesize",
            "1048576",
            &format!("https://api.github.com/repos/{repo}/releases/tags/{tag}"),
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse(&output.stdout, tag, asset)
}

fn parse(data: &[u8], tag: &str, asset: Option<&str>) -> Option<Release> {
    let json: Value = serde_json::from_slice(data).ok()?;
    if json["tag_name"] != tag {
        return None;
    }
    let size = asset.and_then(|name| {
        json["assets"]
            .as_array()?
            .iter()
            .find(|a| a["name"] == name)?["size"]
            .as_u64()
            .filter(|n| *n > 0)
    });
    let body = json["body"].as_str().unwrap_or_default();
    Some(Release {
        size,
        lines: format_body(body),
    })
}

fn format_body(body: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    for entry in body.lines().filter_map(line).take(100) {
        // A squash title can repeat the preceding, truncated commit subject.
        if let (Some(Line::Bullet(previous)), Line::Bullet(current)) = (lines.last(), &entry)
            && previous
                .strip_suffix('…')
                .is_some_and(|prefix| !prefix.is_empty() && current.starts_with(prefix))
        {
            lines.pop();
        }
        lines.push(entry);
    }
    lines
}

pub(super) fn installed(since: Option<&Version>) -> Release {
    let current = Version::parse(super::INSTALLED).expect("Cargo package version");
    bundled(include_str!("../../CHANGELOG.md"), &current, since)
}

// release-please writes newest first. Without a known previous version,
// only show the installed release, including when opened from Help.
fn bundled(changelog: &str, current: &Version, since: Option<&Version>) -> Release {
    let mut sections = Vec::new();
    for section in changelog.split("\n## ") {
        let Some((header, body)) = section.split_once('\n') else {
            continue;
        };
        let header = header.strip_prefix("## ").unwrap_or(header);
        let Some((number, _)) = header.strip_prefix('[').and_then(|s| s.split_once(']')) else {
            continue;
        };
        let Ok(version) = Version::parse(number) else {
            continue;
        };
        let include = match since {
            Some(last) => {
                version.cmp_precedence(last).is_gt() && version.cmp_precedence(current).is_le()
            }
            None => version.cmp_precedence(current).is_eq(),
        };
        if !include {
            continue;
        }
        let lines = format_body(body);
        if !lines.is_empty() {
            sections.push((version, lines));
        }
    }
    let mut release = Release::default();
    let multiple = sections.len() > 1;
    for (number, lines) in sections {
        if multiple || !number.cmp_precedence(current).is_eq() {
            release.lines.push(Line::Version(format!("v{number}")));
        }
        release.lines.extend(lines);
    }
    release
}

// Show release-please sections as plain text. Keep links, embedded images
// and the full history on the release page.
fn line(raw: &str) -> Option<Line> {
    static COMMIT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r" \(\[[0-9a-f]{7,40}\]\(https://github\.com/[^)]+/commit/[0-9a-f]+\)\)$")
            .unwrap()
    });
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"!?\[([^\]]*)\]\([^)]+\)").unwrap());
    let raw = raw.trim();
    if raw.is_empty() || raw.starts_with("## [") && raw.contains("/compare/") {
        return None;
    }
    let (kind, text): (fn(String) -> Line, _) = if let Some(title) = raw.strip_prefix('#') {
        (Line::Heading, title.trim_start_matches('#').trim())
    } else if let Some(item) = raw.strip_prefix("* ").or_else(|| raw.strip_prefix("- ")) {
        (Line::Bullet, item)
    } else {
        (Line::Text, raw)
    };
    let text = COMMIT.replace(text, "");
    let text = LINK
        .replace_all(&text, "$1")
        .replace("**", "")
        .replace('`', "");
    (!text.is_empty()).then(|| kind(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packaged_version_has_release_notes() {
        assert!(
            installed(None)
                .lines
                .iter()
                .any(|line| matches!(line, Line::Bullet(_) | Line::Text(_)))
        );
    }

    #[test]
    fn bundled_notes_only_include_missed_releases_in_newest_first_order() {
        let history = concat!(
            "# Changelog\n\n## [0.11.0](url)\n* future\n\n",
            "## [0.10.0](url)\r\n### Features\r\n* new\r\n\n",
            "## [invalid]\n* unknown\n\n",
            "## [0.9.0](url)\n* install on Windows and…\n* install on Windows and Linux\n\n",
            "## [0.8.0](url)\n* old",
        );
        let current = Version::new(0, 10, 0);
        assert_eq!(
            bundled(history, &current, Some(&Version::new(0, 8, 0))).lines,
            [
                Line::Version("v0.10.0".into()),
                Line::Heading("Features".into()),
                Line::Bullet("new".into()),
                Line::Version("v0.9.0".into()),
                Line::Bullet("install on Windows and Linux".into()),
            ]
        );
        for since in [None, Some(Version::new(0, 9, 0))] {
            assert_eq!(
                bundled(history, &current, since.as_ref()).lines,
                [Line::Heading("Features".into()), Line::Bullet("new".into())]
            );
        }
        assert!(
            bundled(history, &Version::new(0, 12, 0), None)
                .lines
                .is_empty()
        );
    }

    #[test]
    fn exact_release_and_asset_only() {
        let data = br#"{"tag_name":"v1.0.0","assets":[{"name":"app.sig","size":10},{"name":"app","size":42}]}"#;
        assert!(parse(data, "v2.0.0", None).is_none());
        let release = parse(data, "v1.0.0", Some("app")).unwrap();
        assert_eq!(release.size, Some(42));
        assert!(release.lines.is_empty());
        assert_eq!(parse(data, "v1.0.0", Some("other")).unwrap().size, None);
        assert!(parse(b"bad response", "v1.0.0", None).is_none());
    }

    #[test]
    fn only_removes_truncated_bullets_when_the_full_subject_follows() {
        let data = serde_json::json!({
            "tag_name": "v1", "body": "* other…\n* install on Windows and…\n* install on Windows and Linux"
        });
        let release = parse(&serde_json::to_vec(&data).unwrap(), "v1", None).unwrap();
        assert_eq!(
            release.lines,
            vec![
                Line::Bullet("other…".into()),
                Line::Bullet("install on Windows and Linux".into())
            ]
        );
    }

    #[test]
    fn formats_release_please_notes_without_commit_links() {
        let notes = "## [1.0](https://github.com/org/app/compare/v0...v1) (2026-12-01)\r\n\r\n### Bug Fixes\r\n* **ui:** fix [tabs](https://example.com) ([123abcd](https://github.com/org/app/commit/123abcdef))\n- use `curl`";
        assert_eq!(
            notes.lines().filter_map(line).collect::<Vec<_>>(),
            vec![
                Line::Heading("Bug Fixes".into()),
                Line::Bullet("ui: fix tabs".into()),
                Line::Bullet("use curl".into()),
            ]
        );
    }
}
