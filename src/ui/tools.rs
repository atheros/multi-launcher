use super::*;
use crate::explorer::merge::{Page, Proposal, Review};
use crate::explorer::preview::{self, Preview};
use gpui_component::{
    Disableable,
    checkbox::Checkbox,
    diff::{Diff, DiffMode},
    input::{Editor, Textarea},
};
use std::path::Path;

fn empty(message: impl Into<SharedString>) -> Div {
    col()
        .size_full()
        .justify_center()
        .items_center()
        .p_3()
        .text_color(rgb(MUTED))
        .child(message.into())
}

impl Launcher {
    pub(super) fn tools_rail(&self, cx: &mut Context<Self>) -> Div {
        let collapsed = self.panels.hide_tools;
        let running = self
            .sessions
            .iter()
            .filter(|(k, s)| s.live && Some(&k.0) == self.selected.as_ref())
            .count();
        let changes = self
            .repo()
            .and_then(|r| self.repositories.get(r))
            .and_then(|r| r.summary.as_ref())
            .map_or(0, |s| s.added + s.modified + s.deleted);
        let failed_scripts = self
            .sessions
            .iter()
            .any(|(k, s)| s.unread_failure && Some(&k.0) == self.selected.as_ref());
        let failed_terminals = self
            .terminals
            .tabs
            .values()
            .any(|t| t.unread_failure && Some(&t.path) == self.selected.as_ref());
        let mut rail = col()
            .h_full()
            .w(px(45.))
            .flex_shrink_0()
            .bg(rgb(HEADER))
            .border_r_1()
            .border_color(rgb(EDGE))
            .items_center()
            .py_2()
            .gap_2();
        for (mode, glyph, hint) in [
            (
                Mode::Scripts,
                "file-play",
                format!(
                    "{} · {}",
                    tr("Scripts"),
                    i18n::interpolate("{} running", &[&running])
                ),
            ),
            (Mode::Files, "files", tr("Files").to_owned()),
            (
                Mode::Changes,
                "git-compare",
                format!("Git · {} ({changes})", tr("Changes")),
            ),
            (
                Mode::Terminals,
                "square-terminal",
                format!(
                    "{} ({})",
                    tr("Terminals"),
                    self.terminals.count(self.selected.as_ref())
                ),
            ),
        ] {
            let selected = mode == self.explorer.mode;
            let color = if selected { BLUE } else { MUTED };
            rail = rail.child(
                row()
                    .id(("mode", mode as usize))
                    .relative()
                    .size(px(35.))
                    .justify_center()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER)))
                    .when(selected, |s| {
                        s.bg(rgb(SELECT)).child(
                            div()
                                .absolute()
                                .left(px(-5.))
                                .w(px(2.))
                                .h(px(23.))
                                .bg(rgb(BLUE)),
                        )
                    })
                    .child(icon(glyph, color).size(px(18.)))
                    .when(
                        (mode == Mode::Scripts && failed_scripts)
                            || (mode == Mode::Terminals && failed_terminals),
                        |s| s.child(dot(RED).absolute().top_0().right_0()),
                    )
                    .when(mode == Mode::Scripts && running > 0, |s| {
                        s.child(dot(GREEN).absolute().bottom_0().right_0())
                    })
                    .when(
                        mode == Mode::Terminals && self.terminals.count(self.selected.as_ref()) > 0,
                        |s| s.child(dot(GREEN).absolute().bottom_0().right_0()),
                    )
                    .when(mode == Mode::Changes && changes > 0, |s| {
                        s.child(
                            div()
                                .absolute()
                                .top(px(-3.))
                                .right(px(-2.))
                                .px_1()
                                .rounded_full()
                                .bg(rgb(DIRTY))
                                .text_color(rgb(INK))
                                .text_size(px(10.))
                                .line_height(px(14.))
                                .font_weight(FontWeight::BOLD)
                                .child(if changes > 99 {
                                    "99+".into()
                                } else {
                                    changes.to_string()
                                }),
                        )
                    })
                    .tooltip(tip(
                        hint,
                        (mode == Mode::Terminals).then_some(Command::ShowShells),
                    ))
                    .on_click(cx.listener(move |app, _, _, cx| app.switch_mode(mode, cx))),
            );
        }
        let (glyph, hint) = if collapsed {
            ("panel-left-open", tr("Expand tools sidebar"))
        } else {
            ("panel-left-close", tr("Collapse tools sidebar"))
        };
        rail.child(div().flex_1()).child(
            command_icon("toggle-tools", glyph, hint, WHITE, Command::Tools)
                .on_click(cx.listener(|app, _, win, cx| app.execute(Command::Tools, win, cx))),
        )
    }

    pub(super) fn tools_panel(&self, path: &PathBuf, cx: &mut Context<Self>) -> Div {
        let files = match self.explorer.mode {
            Mode::Terminals => return self.terminal_list(path, cx),
            Mode::Scripts => return self.script_list(path, cx),
            Mode::Files => true,
            Mode::Changes => false,
        };
        let title = if files { tr("Files") } else { tr("Changes") };
        let refresh = if files {
            tr("Refresh repository files")
        } else {
            tr("Refresh Git changes")
        };
        col()
            .size_full()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(EDGE))
            .child(
                bar()
                    .child(text(title).flex_1().font_weight(FontWeight::SEMIBOLD))
                    .child(
                        icon_button("refresh-tools", "refresh-cw", refresh, MUTED).on_click(
                            cx.listener(move |app, _, _, cx| {
                                if files {
                                    app.reload_files(cx);
                                } else {
                                    app.refresh_git(Duration::ZERO, cx);
                                }
                            }),
                        ),
                    ),
            )
            .child(if files {
                self.files_list(cx)
            } else {
                self.changes_list(cx)
            })
    }

    fn files_list(&self, cx: &mut Context<Self>) -> Div {
        let ex = &self.explorer;
        if let Some(e) = &ex.files_error {
            return empty(e.clone());
        }
        if ex.tree.read(cx).entry(0).is_none() {
            return empty(if ex.files_task.is_some() {
                tr("Loading files…")
            } else {
                tr("No files")
            });
        }
        let owner = cx.weak_entity();
        let rows = tree(&ex.tree, move |ix, entry, selected, _, cx| {
            let item = entry.item();
            let folder = entry.is_folder();
            let glyph = if folder {
                if entry.is_expanded() {
                    "folder-open"
                } else {
                    "folder"
                }
            } else if preview::image_format(Path::new(item.id.as_ref() as &str)).is_some() {
                "file-image"
            } else {
                "file-code"
            };
            let mut status = None;
            let dirty = owner.upgrade().is_some_and(|owner| {
                let app = owner.read(cx);
                status = app
                    .repo()
                    .and_then(|r| app.repositories.get(r))
                    .and_then(|state| state.summary.as_ref())
                    .and_then(|s| s.file_status(item.id.as_ref() as &str));
                app.repo()
                    .and_then(|r| {
                        app.explorer
                            .documents
                            .get(&r.join(item.id.as_ref() as &str))
                    })
                    .is_some_and(|d| d.dirty)
            });
            let line = row()
                .min_w_0()
                .flex_1()
                .gap_1()
                .child(expand_slot(folder, entry.is_expanded()))
                .child(icon(glyph, if folder || selected { BLUE } else { MUTED }))
                .child(
                    text(item.label.clone())
                        .text_size(px(13.))
                        .flex_1()
                        .when_some(status, |s, status| {
                            s.text_color(rgb(match status {
                                git::FileStatus::Added => GREEN,
                                git::FileStatus::Modified => BLUE,
                                git::FileStatus::Ignored => MUTED,
                            }))
                        }),
                )
                .when(dirty, |s| s.child(dot(DIRTY)))
                .id("file-name")
                .tooltip(project_tip(item.id.to_string()));
            ListItem::new(ix)
                .h(px(30.))
                .pr_1()
                .pl(px(4. + (entry.depth().min(7) as f32) * 12.))
                .rounded_md()
                .when(selected, |s| s.bg(rgb(SELECT)))
                .child(line)
        });
        div().flex_1().min_h_0().p_2().child(rows)
    }

    fn commit_form(
        &self,
        state: &git_panel::Repository,
        staged: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(draft) = &state.draft else {
            return div();
        };
        let message = draft.read(cx).value();
        let committing = matches!(state.busy, Some(git::Action::Commit { .. }));
        let blocked = state.summary.as_ref().is_some_and(|s| s.blocked);
        let hint = if blocked {
            tr("Resolve conflicts or unsupported paths in Git first")
        } else if state.busy.is_some() {
            tr("Git operation in progress")
        } else if staged == 0 {
            tr("Check a file to stage it first")
        } else if message.trim().is_empty() {
            tr("Enter a commit message")
        } else {
            ""
        };
        let upstream = state.summary.as_ref().and_then(|s| s.upstream.as_deref());
        let mut actions = row().flex_wrap().gap_1();
        for (push, title) in [(false, tr("Commit")), (true, tr("Commit and push"))] {
            let reason = if push && upstream.is_none() {
                tr("Set an upstream branch in Git to enable pushing")
            } else {
                hint
            };
            let enabled = reason.is_empty();
            let tip = if !enabled {
                reason.to_owned()
            } else if let Some(target) = upstream.filter(|_| push) {
                i18n::interpolate(
                    "Commit staged changes and push all outgoing commits to {}",
                    &[&target],
                )
            } else {
                tr("Commit staged changes locally").to_owned()
            };
            let message = message.clone();
            actions = actions.child(
                row()
                    .id(title)
                    .h(px(30.))
                    .flex_grow(1.)
                    .flex_shrink_0()
                    .px_2()
                    .rounded_md()
                    .justify_center()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .bg(rgb(HOVER))
                    .text_color(rgb(MUTED))
                    .child(title)
                    .tooltip(project_tip(tip))
                    .when(enabled, |el| {
                        el.cursor_pointer()
                            .bg(rgb(if push { SELECT } else { BLUE }))
                            .text_color(rgb(if push { BLUE } else { INK }))
                            .hover(move |s| s.bg(rgb(if push { EDGE } else { BLUE_HOVER })))
                            .active(|s| s.bg(rgb(RUN)).text_color(rgb(INK)))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.run_git(
                                    git::Action::Commit {
                                        message: message.to_string(),
                                        push,
                                    },
                                    cx,
                                );
                            }))
                    }),
            );
        }
        let status = if let Some(action) = &state.busy {
            format!("{}…", action.label())
        } else if let Some(status) = state.commit_status.filter(|_| message.is_empty()) {
            tr(status).to_owned()
        } else if staged == 1 {
            tr("1 file staged").to_owned()
        } else {
            i18n::interpolate("{} files staged", &[&staged])
        };
        col()
            .flex_shrink_0()
            .p_2()
            .gap_2()
            .border_t_1()
            .border_color(rgb(EDGE))
            .child(
                row()
                    .gap_1()
                    .child(icon(
                        "git-commit-horizontal",
                        if state.failed { RED } else { BLUE },
                    ))
                    .child(label(status)),
            )
            .when(blocked, |el| {
                el.child(div().text_size(px(12.)).text_color(rgb(RED)).child(hint))
            })
            .child(Textarea::new(draft).small().readonly(committing))
            .child(actions)
    }

    fn changes_list(&self, cx: &mut Context<Self>) -> Div {
        let state = self.repo().and_then(|r| self.repositories.get(r));
        let Some((state, summary)) = state.and_then(|r| Some((r, r.summary.as_ref()?))) else {
            return empty(if state.is_some_and(|r| r.error.is_some()) {
                tr("Git unavailable")
            } else {
                tr("Checking Git…")
            });
        };
        let panel = col().flex_1();
        let staged = summary.changes.iter().filter(|c| c.staged).count();
        let footer = self.commit_form(state, staged, cx);
        if summary.changes.is_empty() {
            return panel
                .child(
                    empty(if summary.dirty() {
                        tr("No previewable paths")
                    } else {
                        tr("Working tree clean")
                    })
                    .flex_1(),
                )
                .child(footer);
        }
        let can_toggle = state.busy.is_none() && !summary.blocked;
        let owner = cx.entity();
        let summary = summary.clone();
        let collapsed = state.collapsed;
        enum Entry {
            Group {
                group: usize,
                count: usize,
                checked: bool,
                mixed: bool,
            },
            File {
                index: usize,
                partial: bool,
            },
        }
        let mut entries = Vec::new();
        let split = summary.changes.partition_point(|c| c.kind != '?');
        for (group, range) in [0..split, split..summary.changes.len()]
            .into_iter()
            .enumerate()
        {
            if range.is_empty() {
                continue;
            }
            let changes = &summary.changes[range.clone()];
            let count = changes.chunk_by(|a, b| a.path == b.path).count();
            let checked = changes.iter().all(|c| c.staged);
            let mixed = !checked && changes.iter().any(|c| c.staged);
            entries.push(Entry::Group {
                group,
                count,
                checked,
                mixed,
            });
            if !collapsed[group] {
                let mut index = range.start;
                for file in changes.chunk_by(|a, b| a.path == b.path) {
                    entries.push(Entry::File {
                        index,
                        partial: file.len() == 2,
                    });
                    index += file.len();
                }
            }
        }
        let rows = uniform_list("changes", entries.len(), move |range, _, cx| {
            let app = owner.read(cx);
            range
                .map(|ix| {
                    let target = owner.downgrade();
                    let handler = target.clone();
                    let (index, partial) = match entries[ix] {
                        Entry::File { index, partial } => (index, partial),
                        Entry::Group {
                            group,
                            count,
                            checked,
                            mixed,
                        } => {
                            let title = if group == 0 {
                                tr("Changes")
                            } else {
                                tr("Unversioned Files")
                            };
                            let snapshot = summary.clone();
                            let hint = if checked {
                                tr("Unstage all files in this group")
                            } else {
                                tr("Stage all files in this group, including remaining edits")
                            };
                            return row()
                                .h(px(32.))
                                .w_full()
                                .gap_1()
                                .child(
                                    Checkbox::new(("group-check", group))
                                        .small()
                                        .checked(checked)
                                        .indeterminate(mixed)
                                        .accessibility_label(title)
                                        .tooltip(hint)
                                        .disabled(!can_toggle)
                                        .on_change(move |stage, _, cx| {
                                            let files = snapshot
                                                .changes
                                                .iter()
                                                .filter(|c| {
                                                    (c.kind == '?') == (group == 1)
                                                        && c.staged != *stage
                                                })
                                                .cloned()
                                                .collect();
                                            let _ = handler.update(cx, |app, cx| {
                                                app.run_git(git::Action::Toggle(files), cx)
                                            });
                                        }),
                                )
                                .child(
                                    row()
                                        .id(("change-group", group))
                                        .gap_1()
                                        .h_full()
                                        .min_w_0()
                                        .flex_1()
                                        .cursor_pointer()
                                        .rounded_md()
                                        .hover(|s| s.bg(rgb(HOVER)))
                                        .child(
                                            icon(
                                                if collapsed[group] {
                                                    "chevron-right"
                                                } else {
                                                    "chevron-down"
                                                },
                                                MUTED,
                                            )
                                            .size(px(12.)),
                                        )
                                        .child(label(title).text_color(rgb(WHITE)))
                                        .child(muted(count.to_string()).flex_shrink_0())
                                        .on_click(move |_, _, cx| {
                                            let _ = target.update(cx, |app, cx| {
                                                if let Some(repo) = app.repo().cloned() {
                                                    app.repositories
                                                        .entry(repo)
                                                        .or_default()
                                                        .collapsed[group] = !collapsed[group];
                                                    cx.notify();
                                                }
                                            });
                                        }),
                                )
                                .into_any_element();
                        }
                    };
                    let change = summary.changes[index].clone();
                    let toggle = summary.changes[index + usize::from(partial)].clone();
                    let selected = app
                        .explorer
                        .change
                        .as_ref()
                        .is_some_and(|c| c == &change || c == &toggle);
                    let name = Path::new(&change.path);
                    let folder = name
                        .parent()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    let color = match change.kind {
                        'A' | '?' => RUN,
                        'D' | 'U' => RED,
                        _ => DIRTY,
                    };
                    let title = match &change.original {
                        Some(old) => format!("{old} → {}", change.path),
                        None => change.path.clone(),
                    };
                    let hint = if partial {
                        tr("Partially staged · Check to stage remaining edits")
                    } else if change.staged {
                        tr("Unstage file")
                    } else {
                        tr("Stage entire file")
                    };
                    row()
                        .w_full()
                        .h(px(32.))
                        .pl_4()
                        .gap_1()
                        .child(
                            Checkbox::new(("file-check", ix))
                                .small()
                                .checked(change.staged)
                                .indeterminate(partial)
                                .accessibility_label(title.clone())
                                .tooltip(hint)
                                .disabled(!can_toggle)
                                .on_change(move |_, _, cx| {
                                    let _ = handler.update(cx, |app, cx| {
                                        app.run_git(git::Action::Toggle(vec![toggle.clone()]), cx)
                                    });
                                }),
                        )
                        .child(
                            row()
                                .id(("change", ix))
                                .h_full()
                                .min_w_0()
                                .flex_1()
                                .px_1()
                                .gap_1()
                                .rounded_md()
                                .cursor_pointer()
                                .when(selected, |s| s.bg(rgb(SELECT)))
                                .hover(|s| s.bg(rgb(HOVER)))
                                .child(icon("file-code", MUTED))
                                .child(
                                    text(projects::name(name))
                                        .text_size(px(13.))
                                        .max_w(relative(0.7)),
                                )
                                .child(muted(folder).flex_1())
                                .child(
                                    label(change.kind.to_string())
                                        .flex_shrink_0()
                                        .text_color(rgb(color)),
                                )
                                .tooltip(project_tip(title))
                                .on_click(move |_, _, cx| {
                                    let _ = target.update(cx, |app, cx| {
                                        if let Some(repo) = app.repo().cloned() {
                                            app.repositories.entry(repo).or_default().show = false;
                                        }
                                        app.load_change(change.clone(), cx);
                                        cx.notify();
                                    });
                                }),
                        )
                        .into_any_element()
                })
                .collect()
        });
        panel
            .child(div().flex_1().min_h_0().p_2().child(rows.size_full()))
            .child(footer)
    }

    pub(super) fn main_content(&self, cx: &mut Context<Self>) -> Div {
        if self
            .repo()
            .and_then(|r| self.repositories.get(r))
            .is_some_and(|r| r.show)
        {
            return self.console(cx);
        }
        match self.explorer.mode {
            Mode::Scripts => self.console(cx),
            Mode::Terminals => self.terminal_content(cx),
            Mode::Files => self.file_view(cx),
            Mode::Changes => self.change_view(cx),
        }
    }

    fn review_view(&self, header: Div, review: &Review, cx: &mut Context<Self>) -> Div {
        let merge = review.page == Page::Merge;
        let view = if merge {
            review.merged.as_ref().unwrap()
        } else {
            &review.external
        };
        let split = view.read(cx).mode() == DiffMode::Split;
        let conflicts = matches!(review.proposal, Proposal::Conflicts) && merge;
        let remaining = review.unresolved(cx);
        let mut header = header.child(
            button("back-to-draft", "arrow-left", tr("Draft"), WHITE)
                .tooltip(project_tip(tr("Return to your draft without saving")))
                .on_click(cx.listener(|app, _, _, cx| app.review_page(Page::Editor, cx))),
        );
        if !conflicts {
            let view = view.clone();
            header = header.child(
                icon_button(
                    "compare-mode",
                    if split { "rows-2" } else { "columns-2" },
                    if split {
                        tr("Show unified diff")
                    } else {
                        tr("Show side-by-side diff")
                    },
                    BLUE,
                )
                .on_click(cx.listener(move |_, _, _, cx| {
                    view.update(cx, |v, cx| {
                        v.set_mode(
                            if split {
                                DiffMode::Unified
                            } else {
                                DiffMode::Split
                            },
                            cx,
                        )
                    });
                    cx.notify();
                })),
            );
        }
        let mut tabs = bar().h(px(40.)).gap_1().bg(rgb(HEADER));
        for (page, id, glyph, label) in [
            (Page::External, "disk-changes", "file-diff", tr("On disk")),
            (Page::Merge, "merge", "git-merge", tr("Merge")),
        ] {
            if page == Page::Merge && review.merged.is_none() {
                continue;
            }
            let active = page == review.page;
            tabs = tabs.child(
                button(id, glyph, label, if active { BLUE } else { MUTED })
                    .when(active, |s| s.bg(rgb(SELECT)))
                    .on_click(cx.listener(move |app, _, _, cx| app.review_page(page, cx))),
            );
        }
        let info = match (&review.proposal, merge) {
            (Proposal::Unavailable(e), _) => format!("{} · {e}", tr("Merge unavailable")),
            (_, false) => tr("Last saved → On disk · Your draft is unchanged").into(),
            (Proposal::Conflicts, true) => i18n::interpolate(
                "Current = your draft · Incoming = on disk · {} unresolved",
                &[&remaining],
            ),
            (Proposal::Clean(_), true) => {
                tr("On disk → Proposed merge · Apply to review in the editor").into()
            }
        };
        if merge && remaining == 0 {
            tabs = tabs.child(div().flex_1()).child(
                button("apply-merge", "check", tr("Apply"), RUN)
                    .tooltip(project_tip(tr("Apply to the editor without saving")))
                    .on_click(cx.listener(|app, _, win, cx| app.apply_merge(win, cx))),
            );
        }
        col()
            .size_full()
            .child(header)
            .child(tabs)
            .child(
                div()
                    .px_3()
                    .py_2()
                    .text_size(px(12.))
                    .text_color(rgb(if remaining > 0 && merge { DIRTY } else { MUTED }))
                    .child(info),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(Diff::new(view).header_visible(false).size_full()),
            )
    }

    fn file_view(&self, cx: &mut Context<Self>) -> Div {
        let ex = &self.explorer;
        let Some(path) = self.file_path() else {
            return empty(tr("Select a file to edit"));
        };
        let name = ex.file.clone().unwrap();
        let glyph = if preview::image_format(&path).is_some() {
            "file-image"
        } else {
            "file-code"
        };
        let mut header = bar().child(icon(glyph, MUTED)).child(
            text(name.clone())
                .flex_1()
                .id("path")
                .tooltip(project_tip(name.clone())),
        );
        let Some(doc) = ex.documents.get(&path) else {
            let body = match &ex.preview {
                Some(Preview::Image(data)) => {
                    let size = data.size(0);
                    header =
                        header.child(muted(format!("{} × {} px", size.width.0, size.height.0)));
                    col().flex_1().child(image_view::ImageView(data.clone()))
                }
                Some(Preview::Binary(status)) => {
                    let reveal = path.clone();
                    col()
                        .size_full()
                        .justify_center()
                        .items_center()
                        .gap_3()
                        .p_3()
                        .child(text(tr("Binary file")))
                        .when_some(status.message(), |el, msg| el.child(muted(msg)))
                        .child(
                            Button::new("open-binary")
                                .primary()
                                .label(tr("Open with default app"))
                                .disabled(!status.can_open() || ex.file_task.is_some())
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.open_binary(path.clone(), cx)
                                })),
                        )
                        .child(
                            Button::new("reveal-binary")
                                .ghost()
                                .label(tr(menus::OPEN_FOLDER))
                                .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
                        )
                }
                Some(Preview::Error(error)) => empty(error.clone()),
                _ => empty(tr("Loading file…")),
            };
            return col().size_full().child(header).child(body);
        };
        let markdown = markdown::supported(&path);
        let reviewing = doc.review.as_ref().is_some_and(|r| r.page != Page::Editor);
        if markdown && !reviewing {
            header = header.child(markdown::switch(doc.markdown.is_some(), cx));
        }
        if doc.dirty || doc.review.is_some() || doc.error.is_some() || doc.saving {
            let dirty = doc.dirty;
            let (status, color) = if doc.review.is_some() {
                (tr("Changed on disk"), DIRTY)
            } else if doc.saving {
                (tr("Saving…"), BLUE)
            } else if doc.error.is_some() {
                (tr("Save failed"), RED)
            } else if doc.manual_only {
                (tr("Save manually"), DIRTY)
            } else {
                (tr("Modified"), DIRTY)
            };
            header = header
                .when(!reviewing, |el| {
                    el.child(muted(status).text_color(rgb(color)))
                })
                .when(dirty, |el| el.child(dot(DIRTY)))
                .when(dirty || doc.review.is_some(), |el| {
                    el.child(
                        icon_button(
                            "discard-draft",
                            "refresh-cw",
                            tr("Discard draft and reload from disk"),
                            MUTED,
                        )
                        .on_click(cx.listener(move |app, _, win, cx| {
                            if !dirty {
                                app.load_file(name.clone(), cx);
                                return;
                            }
                            if let Some(doc) = app.explorer.documents.get_mut(&path) {
                                doc.cancel_pending_save();
                                cx.notify();
                            }
                            let owner = cx.weak_entity();
                            let name = name.clone();
                            let path = path.clone();
                            win.open_alert_dialog(cx, move |dialog, _, _| {
                                let owner = owner.clone();
                                let name = name.clone();
                                let path = path.clone();
                                dialog
                                    .confirm()
                                    .title(tr("Discard unsaved edits?"))
                                    .description(name.clone())
                                    .ok_text(tr("Discard"))
                                    .on_ok(move |_, _, cx| {
                                        let _ = owner.update(cx, |app, cx| {
                                            app.explorer.documents.remove(&path);
                                            if app.file_path().as_ref() == Some(&path) {
                                                app.load_file(name.clone(), cx);
                                            }
                                        });
                                        true
                                    })
                            });
                        })),
                    )
                });
            if let Some(review) = &doc.review {
                if reviewing {
                    return self.review_view(header, review, cx);
                }
                header = header
                    .child(button("review", "file-diff", tr("Review"), BLUE).on_click(
                        cx.listener(|app, _, _, cx| app.review_page(Page::External, cx)),
                    ));
            } else {
                header = header.child(
                    button("save-file", "save", tr("Save"), BLUE)
                        .tooltip(command_tip(tr("Save File"), Command::SaveFile))
                        .on_click(cx.listener(|app, _, _, cx| app.save_document(cx))),
                );
            }
        } else if let Some(change) = self
            .repo()
            .and_then(|r| self.repositories.get(r))
            .and_then(|s| s.summary.as_ref())
            .and_then(|s| s.changes.iter().find(|c| c.path == name))
            .cloned()
        {
            header = header.child(
                icon_button("file-diff", "git-compare", tr("View diff"), MUTED).on_click(
                    cx.listener(move |app, _, _, cx| {
                        app.explorer.mode = Mode::Changes;
                        app.load_change(change.clone(), cx);
                    }),
                ),
            );
        }
        col()
            .size_full()
            .child(header)
            .when_some(doc.error.clone(), |panel, err| {
                panel.child(
                    div()
                        .px_3()
                        .py_2()
                        .text_size(px(12.))
                        .text_color(rgb(RED))
                        .child(err),
                )
            })
            .child({
                let body = div().flex_1().min_h_0().overflow_hidden();
                if let Some(state) = &doc.markdown {
                    body.p_4().child(markdown::view(
                        state,
                        self.repo().unwrap(),
                        ex.file.as_deref().unwrap(),
                    ))
                } else {
                    body.child(
                        Editor::new(&doc.editor)
                            .bordered(false)
                            .size_full()
                            .h(relative(1.)),
                    )
                }
            })
    }

    fn change_view(&self, cx: &mut Context<Self>) -> Div {
        let ex = &self.explorer;
        let Some(change) = &ex.change else {
            return empty(tr("No change selected"));
        };
        let title = format!(
            "{} · {}",
            if change.staged {
                tr("Staged")
            } else if change.kind == '?' {
                tr("Unversioned")
            } else {
                tr("Unstaged")
            },
            change.path
        );
        let (glyph, hint) = if ex.split {
            ("rows-2", tr("Show unified diff"))
        } else {
            ("columns-2", tr("Show side-by-side diff"))
        };
        let mut header = bar()
            .child(icon("file-diff", MUTED))
            .child(
                text(title.clone())
                    .flex_1()
                    .id("diff-title")
                    .tooltip(project_tip(title)),
            )
            .child(
                icon_button("split-diff", glyph, hint, BLUE).on_click(cx.listener(
                    |app, _, _, cx| {
                        let ex = &mut app.explorer;
                        ex.split = !ex.split;
                        if let Some(diff) = &ex.diff {
                            diff.update(cx, |state, cx| {
                                state.set_mode(
                                    if ex.split {
                                        DiffMode::Split
                                    } else {
                                        DiffMode::Unified
                                    },
                                    cx,
                                )
                            });
                        }
                        cx.notify();
                    },
                )),
            );
        if change.kind != 'D' {
            let name = change.path.clone();
            header = header.child(
                button("open-file", "file-code", tr("Open file"), BLUE).on_click(cx.listener(
                    move |app, _, _, cx| {
                        app.switch_mode(Mode::Files, cx);
                        app.load_file(name.clone(), cx);
                        app.reveal_file(cx);
                    },
                )),
            );
        }
        let mut panel = col().size_full().child(header);
        if change.kind != '?'
            && let Some(state) = self.repo().and_then(|r| self.repositories.get(r))
            && let Some(summary) = state.summary.as_ref()
            && let Some(other) = summary
                .changes
                .iter()
                .find(|c| c.kind != '?' && c.path == change.path && c.staged != change.staged)
                .cloned()
        {
            let staged = if change.staged {
                change.clone()
            } else {
                other.clone()
            };
            let switch = if change.staged {
                tr("View unstaged")
            } else {
                tr("View staged")
            };
            panel =
                panel.child(
                    bar()
                        .h(px(36.))
                        .gap_1()
                        .child(label(tr("Partially staged")).flex_1())
                        .child(button("other-diff", "git-compare", switch, BLUE).on_click(
                            cx.listener(move |app, _, _, cx| {
                                app.load_change(other.clone(), cx);
                                cx.notify();
                            }),
                        ))
                        .when(state.busy.is_none() && !summary.blocked, |el| {
                            el.child(
                                button("unstage-partial", "minus", tr("Unstage"), WHITE).on_click(
                                    cx.listener(move |app, _, _, cx| {
                                        app.run_git(git::Action::Toggle(vec![staged.clone()]), cx)
                                    }),
                                ),
                            )
                        }),
                );
        }
        if let Some(diff) = &ex.diff {
            panel = panel.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(Diff::new(diff).size_full()),
            );
        } else {
            panel = panel.child(empty(
                ex.diff_error
                    .clone()
                    .unwrap_or_else(|| tr("Loading changes…").to_owned()),
            ));
        }
        panel
    }
}
