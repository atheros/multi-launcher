use super::*;
use git::Action;
use gpui_component::input::TextareaState;
use std::sync::Arc;

#[derive(Default)]
pub struct Repository {
    pub remotes: Vec<(String, String)>,
    pub summary: Option<Arc<git::Summary>>,
    pub draft: Option<Entity<TextareaState>>,
    pub collapsed: [bool; 2],
    pub commit_status: Option<&'static str>,
    pub error: Option<String>,
    pub busy: Option<Action>,
    pub show: bool,
    pub failed: bool,
    pub unread_failure: bool,
    pub lines: std::collections::VecDeque<git::Output>,
    pub scroll: ScrollHandle,
}

impl Repository {
    fn append(&mut self, line: impl Into<git::Output>) {
        if self.lines.len() >= 500 {
            self.lines.pop_front();
        }
        self.lines.push_back(line.into());
        self.scroll.scroll_to_bottom();
    }
}

impl Launcher {
    pub fn prepare_commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.explorer.mode != Mode::Changes {
            return;
        }
        let Some(repo) = self.repo().cloned() else {
            return;
        };
        let state = self.repositories.entry(repo).or_default();
        if state.draft.is_none() {
            let draft = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .placeholder(tr("Commit message"))
                    .auto_grow(2, 5)
            });
            cx.subscribe(&draft, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            state.draft = Some(draft);
        }
    }

    pub fn repo(&self) -> Option<&PathBuf> {
        self.nav.nodes.get(self.selected.as_ref()?)?.repo.as_ref()
    }

    pub fn script_view(&mut self) {
        self.explorer.mode = Mode::Scripts;
        if let Some(repo) = self.repo().cloned()
            && let Some(state) = self.repositories.get_mut(&repo)
        {
            state.show = false;
        }
    }

    pub fn refresh_git(&mut self, delay: Duration, cx: &mut Context<Self>) {
        self.detail_task = None;
        let Some(repo) = self.repo().cloned() else {
            return;
        };
        if self
            .repositories
            .entry(repo.clone())
            .or_default()
            .busy
            .is_some()
        {
            return;
        }
        let files = self.explorer.mode == Mode::Files;
        self.detail_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let path = repo.clone();
            let (result, remotes) = cx
                .background_spawn(async move {
                    let summary = if files {
                        git::file_summary(&path)
                    } else {
                        git::summary(&path)
                    };
                    (summary, projects::remotes(&path))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.detail_task = None;
                if app.repo() != Some(&repo) {
                    return;
                }
                let state = app.repositories.entry(repo.clone()).or_default();
                state.remotes = remotes;
                match result {
                    Ok(summary) => {
                        app.git.insert(repo, Some(summary.dirty()));
                        state.summary = Some(Arc::new(summary));
                        state.error = None;
                    }
                    Err(e) => {
                        app.git.insert(repo, None);
                        state.summary = None;
                        state.error = Some(e.to_string());
                    }
                }
                app.sync_change(cx);
                cx.notify();
            });
        }));
    }

    pub fn run_git(&mut self, action: Action, cx: &mut Context<Self>) {
        let Some(repo) = self.repo().cloned() else {
            return;
        };
        let state = self.repositories.entry(repo.clone()).or_default();
        if state.busy.is_some() {
            return;
        }
        let expected = state.summary.clone();
        if action == Action::Push && expected.as_ref().is_none_or(|s| s.upstream.is_none()) {
            return;
        }
        let local = matches!(action, Action::Toggle(_) | Action::Commit { .. });
        state.busy = Some(action.clone());
        state.show = !local;
        state.commit_status = None;
        state.failed = false;
        self.detail_task = None;
        let command = match &action {
            Action::Fetch => "git fetch".to_owned(),
            Action::Pull => "git pull --ff-only --no-rebase --no-autostash".to_owned(),
            Action::Push => "git push".to_owned(),
            Action::Toggle(files) => {
                format!("{} · {} ({})", action.label(), tr("Files"), files.len())
            }
            Action::Commit { .. } => "git commit".to_owned(),
        };
        state.append(format!("$ {command}"));
        self.record(format!("{} · {command}", repo.display()));
        cx.notify();

        // Network waits must not occupy GPUI's worker pool.
        let (tx, rx) = async_channel::bounded(128);
        let path = repo.clone();
        let (done, result) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let outcome = git::run(&path, action, expected.as_deref(), &tx);
            let _ = done.send_blocking(outcome);
        });
        cx.spawn(async move |this, cx| {
            while let Ok(line) = rx.recv().await {
                let _ = this.update(cx, |app, cx| {
                    let state = app.repositories.get_mut(&repo).unwrap();
                    state.append(line);
                    for line in std::iter::from_fn(|| rx.try_recv().ok()).take(127) {
                        state.append(line);
                    }
                    if state.show && app.repo() == Some(&repo) {
                        cx.notify();
                    }
                });
            }
            let outcome = result
                .recv()
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!(tr("Git worker stopped"))));
            let _ = this.update(cx, |app, cx| {
                let state = app.repositories.get_mut(&repo).unwrap();
                let action = state.busy.take().unwrap();
                state.failed = !matches!(outcome, Ok(git::Outcome::Complete));
                state.unread_failure |= state.failed;
                if local && state.failed {
                    state.show = true;
                }
                if outcome.is_ok()
                    && let Action::Commit { ref message, push } = action
                {
                    state.commit_status = Some(if state.failed {
                        "Committed · Push failed"
                    } else if push {
                        "Committed and pushed"
                    } else {
                        "Committed locally"
                    });
                    if state
                        .draft
                        .as_ref()
                        .is_some_and(|d| d.read(cx).value().as_ref() == message)
                    {
                        state.draft = None;
                    }
                }
                let message = match outcome {
                    Ok(git::Outcome::Complete) => format!("{} · {}", action.label(), tr("Done")),
                    Ok(git::Outcome::PushFailed(e)) => {
                        format!(
                            "{} · {e}",
                            tr("Committed locally. Push failed. Retry with Push.")
                        )
                    }
                    Err(e) => format!("{} · {} · {e}", action.label(), tr("Failed")),
                };
                state.append(message.clone());
                app.record(format!("{} · {message}", repo.display()));
                if action == Action::Pull {
                    app.script_cache.retain(|p, _| !p.starts_with(&repo));
                }
                if app.repo() == Some(&repo) {
                    if action == Action::Pull {
                        app.select(app.selected.clone().unwrap(), cx);
                        if app.explorer.mode == Mode::Files
                            || app.explorer.tree.read(cx).entry(0).is_some()
                        {
                            app.reload_files(cx);
                        }
                    } else {
                        app.refresh_git(Duration::ZERO, cx);
                    }
                } else {
                    app.repositories.get_mut(&repo).unwrap().summary = None;
                }
                cx.notify();
            });
        })
        .detach();
    }
}
