use super::*;
use boltz_terminal::{TerminalBounds, TerminalSettings};
use std::fmt::Write;
use unicode_width::UnicodeWidthStr;

const WIDTH: usize = 41;

fn padding(columns: usize) -> usize {
    columns.saturating_sub(WIDTH) / 2
}

// Both renderers consume the same spans. Measure terminal cells, including wide translations.
fn spans(code: i32, columns: usize, mut emit: impl FnMut(&str, Rgba, bool)) {
    let width = columns.min(WIDTH);
    let color = rgb(if code == 0 { GREEN } else { RED });
    let mut label = format!("{} {code}", tr("Exit code"));
    if label.width() > width {
        label = code.to_string();
    }
    let gap = width.saturating_sub(label.width());
    let left = gap / 2;
    let right = gap - left;
    let fade = |i: usize, len: usize| {
        let opacity = if len == 1 {
            1.
        } else {
            0.08 + 0.92 * i as f32 / (len - 1) as f32
        };
        rgb(INK).blend(color.opacity(opacity))
    };

    for i in 0..left.saturating_sub(1) {
        emit("─", fade(i, left - 1), false);
    }
    if left > 0 {
        label.insert(0, ' ');
    }
    if right > 0 {
        label.push(' ');
    }
    emit(&label, color, true);
    for i in (0..right.saturating_sub(1)).rev() {
        emit("─", fade(i, right - 1), false);
    }
}

pub(crate) fn terminal(code: i32, columns: usize) -> String {
    let mut out = String::from("\x1b[0m\r\n");
    out.push_str(&" ".repeat(padding(columns)));
    spans(code, columns, |text, color, bold| {
        let [r, g, b, _] = u32::from(color).to_be_bytes();
        let weight = if bold { 1 } else { 22 };
        write!(out, "\x1b[{weight};38;2;{r};{g};{b}m{text}").unwrap();
    });
    out.push_str("\x1b[0m\r\n");
    out
}

pub(super) fn git(code: i32, cx: &App) -> Div {
    let settings = TerminalSettings::get_global(cx);
    let font = font(settings.font_family.clone());
    let font_size = settings.font_size;
    let height = font_size * settings.line_height();
    let system = cx.text_system();
    let cell = system
        .advance(system.resolve_font(&font), font_size, 'm')
        .map(|s| s.width)
        .unwrap_or(font_size * 0.6);
    let marker = canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let columns = TerminalBounds::new(height, cell, bounds).num_columns();
            let mut column = padding(columns);
            // Boltz draws ─ as a pixel-aligned stroke, independent of the font glyph.
            let scale = window.scale_factor();
            let snap = |p: Pixels| (p * scale).round() / scale;
            let stroke = snap(font_size * 0.08).max(px(1. / scale));
            let y = snap((snap(bounds.top()) + snap(bounds.bottom()) - stroke) / 2.);
            let x = |i: usize| bounds.left() + cell * i as f32;
            spans(code, columns, |text, color, bold| {
                if bold {
                    let run = TextRun {
                        len: text.len(),
                        font: font.clone().bold(),
                        color: color.into(),
                        ..Default::default()
                    };
                    let line = window.text_system().shape_line(
                        text.to_owned().into(),
                        font_size,
                        &[run],
                        None,
                    );
                    let origin = point(x(column), bounds.top());
                    line.paint(origin, height, TextAlign::Left, None, window, cx)
                        .ok();
                } else {
                    let left = snap(x(column));
                    let width = snap(x(column + 1)) - left;
                    window.paint_quad(fill(
                        Bounds::new(point(left, y), size(width, stroke)),
                        color,
                    ));
                }
                column += text.width();
            });
        },
    );
    div().h(height).child(marker.size_full())
}

#[cfg(test)]
mod tests {
    use super::{DARK, GREEN, INK, RED, Rgba, UnicodeWidthStr, padding, rgb, spans, terminal};

    fn plain(code: i32, columns: usize) -> String {
        let mut line = String::new();
        spans(code, columns, |text, _, _| line.push_str(text));
        line
    }

    #[test]
    fn centered_markers_fit_the_grid() {
        for code in [0, 1, 42, 128, -1, i32::MIN] {
            for columns in 11..=120 {
                let line = plain(code, columns);
                assert_eq!(line.width(), columns.min(41));
                assert!(line.contains(&code.to_string()));
                let left = padding(columns);
                assert!((columns - left - line.width()).abs_diff(left) <= 1);
            }
        }
        assert_eq!(plain(1, 17), "── Exit code 1 ──");
        assert_eq!(plain(128, 3), "128");
    }

    #[test]
    fn only_the_label_is_bold_and_the_lines_fade_symmetrically() {
        for dark in [false, true] {
            DARK.set(dark);
            for (code, tone) in [(0, GREEN), (128, RED), (-12, RED)] {
                let mut colors = vec![];
                spans(code, 80, |text, color, bold| {
                    assert_eq!(bold, text.contains("Exit code"));
                    colors.push(color);
                });
                let mid = colors.len() / 2;
                assert_eq!(colors[mid], rgb(tone));
                assert_eq!(colors[mid - 1], colors[mid]);
                assert!(colors.iter().eq(colors.iter().rev()));
                let strength = |c: Rgba| (c.r - rgb(INK).r).abs();
                assert!(
                    colors[..mid]
                        .windows(2)
                        .all(|w| strength(w[0]) < strength(w[1]))
                );
            }
        }
        DARK.set(false);
    }

    #[test]
    fn terminal_centers_and_resets_truecolor_output() {
        let output = terminal(0, 51);
        assert!(output.starts_with("\x1b[0m\r\n     \x1b[22;38;2;"));
        assert!(output.contains("\x1b[1;38;2;40;122;55m Exit code 0 "));
        assert!(output.ends_with("─\x1b[0m\r\n"));
    }
}
