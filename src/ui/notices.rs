use super::*;
use std::{cell::Cell, collections::VecDeque, rc::Rc, time::Instant};

const LIMIT: usize = 5;
const DISMISS: Duration = Duration::from_millis(200);
const GAP: Pixels = px(8.);

#[derive(Default)]
pub(crate) struct Notices {
    next_id: usize,
    items: VecDeque<Notice>,
}

struct Notice {
    id: usize,
    message: String,
    height: Rc<Cell<Pixels>>,
    closing: Option<Instant>,
}

impl Notices {
    pub(crate) fn push(&mut self, message: String) {
        if self.items.len() == LIMIT {
            // Reclaim a closing slot first so a burst doesn't discard a visible message.
            let index = self
                .items
                .iter()
                .position(|n| n.closing.is_some())
                .unwrap_or(0);
            self.items.remove(index);
        }
        self.items.push_back(Notice {
            id: self.next_id,
            message,
            height: Default::default(),
            closing: None,
        });
        self.next_id += 1;
    }

    fn dismiss(&mut self, id: usize, now: Instant) {
        if let Some(item) = self.items.iter_mut().find(|n| n.id == id) {
            item.closing.get_or_insert(now);
        }
    }

    fn advance(&mut self, now: Instant, reduce_motion: bool) {
        self.items.retain(|n| {
            n.closing
                .is_none_or(|start| !reduce_motion && now.duration_since(start) < DISMISS)
        });
    }

    pub(super) fn overlay(&mut self, window: &Window, cx: &mut Context<Launcher>) -> Option<Div> {
        let now = Instant::now();
        self.advance(now, cx.reduce_motion());
        if self.items.is_empty() {
            return None;
        }
        if self.items.iter().any(|n| n.closing.is_some()) {
            window.request_animation_frame();
        }
        // Reserve room for menus, status bar and card padding even at minimum window height.
        let max_text = ((window.viewport_size().height - px(100.)) * (1. / LIMIT as f32) - px(26.))
            .clamp(px(36.), px(144.));
        Some(
            col()
                .absolute()
                .right_3()
                .bottom_3()
                .w(px(480.))
                .children(self.items.iter().map(|n| n.card(max_text, now, cx))),
        )
    }
}

impl Notice {
    fn remaining(&self, now: Instant) -> f32 {
        let Some(start) = self.closing else { return 1. };
        let progress = now.duration_since(start).as_secs_f32() / DISMISS.as_secs_f32();
        1. - ease_in_out(progress.min(1.))
    }

    fn card(&self, max_text: Pixels, now: Instant, cx: &mut Context<Launcher>) -> Div {
        let id = self.id;
        let card = row()
            .w_full()
            .occlude()
            .items_start()
            .rounded_lg()
            .shadow_md()
            .border_1()
            .border_color(rgb(EDGE))
            .bg(rgb(HEADER))
            .pl_3()
            .pr_1()
            .py_2()
            .child(icon("circle-alert", DIRTY).mt(px(7.)))
            .child(
                div()
                    .id(("notice-text", id))
                    .flex_1()
                    .min_w_0()
                    .max_h(max_text)
                    .overflow_y_scroll()
                    .py_1()
                    .text_size(px(13.))
                    .child(self.message.clone()),
            )
            .child(
                icon_button(("dismiss", id), "close", tr("Close"), MUTED).on_click(cx.listener(
                    move |app, _, _, cx| {
                        app.notices.dismiss(id, Instant::now());
                        cx.notify();
                    },
                )),
            );
        let slot = div().flex_shrink_0().child(card);
        if self.closing.is_some() {
            let remaining = self.remaining(now);
            slot.overflow_hidden()
                .opacity(remaining)
                .h(self.height.get() * remaining)
                .mt(GAP * remaining)
        } else {
            // Measure the actual wrapped height before collapsing the slot.
            let height = self.height.clone();
            slot.mt(GAP).on_children_prepainted(move |bounds, _, _| {
                height.set(bounds[0].size.height);
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DISMISS, Instant, LIMIT, Notices};

    fn full_stack() -> Notices {
        let mut notices = Notices::default();
        for index in 0..LIMIT {
            notices.push(index.to_string());
        }
        notices
    }

    fn ids(notices: &Notices) -> Vec<usize> {
        notices.items.iter().map(|n| n.id).collect()
    }

    #[test]
    fn only_the_latest_five_are_kept_even_for_repeated_messages() {
        let mut notices = full_stack();
        notices.push("same".into());
        notices.push("same".into());
        assert_eq!(ids(&notices), [2, 3, 4, 5, 6]);
        assert_eq!(notices.items.back().unwrap().message, "same");
    }

    #[test]
    fn dismissals_overlap_without_restarting_or_removing_neighbors() {
        let mut notices = full_stack();
        let start = Instant::now();
        notices.dismiss(2, start);
        notices.dismiss(2, start + DISMISS / 2);
        notices.dismiss(4, start + DISMISS / 2);
        notices.advance(start + DISMISS / 2, false);
        assert_eq!(notices.items[2].remaining(start + DISMISS / 2), 0.5);
        assert_eq!(notices.items[4].remaining(start + DISMISS / 2), 1.);
        assert_eq!(ids(&notices), [0, 1, 2, 3, 4]);
        notices.advance(start + DISMISS, false);
        assert_eq!(ids(&notices), [0, 1, 3, 4]);
        notices.advance(start + DISMISS * 2, false);
        assert_eq!(ids(&notices), [0, 1, 3]);
    }

    #[test]
    fn incoming_message_reuses_closing_slot_and_reduced_motion_skips_delay() {
        let mut notices = full_stack();
        let now = Instant::now();
        notices.dismiss(3, now);
        notices.push("new".into());
        notices.dismiss(3, now);
        assert_eq!(ids(&notices), [0, 1, 2, 4, 5]);
        notices.dismiss(1, now);
        notices.advance(now, true);
        assert_eq!(ids(&notices), [0, 2, 4, 5]);
    }
}
