//! A running copy, move or delete: how far it is, with Pause and Stop. It
//! takes the undo pill's place at the foot of the files, and only once the
//! work has lasted long enough to be worth watching.
use super::*;
use crate::appearance::Palette;
use crate::file_progress::{Progress, Transfer};
use std::time::{Duration, Instant};

/// Shorter operations finish before a pill could be read.
const APPEAR: Duration = Duration::from_millis(500);

pub(super) struct Running {
    now: Transfer,
    started: Instant,
    paused: bool,
    stopping: bool,
    /// The last sample, and the smoothed bytes per second.
    sample: (Instant, u64),
    rate: f64,
}
impl Running {
    fn new() -> Self {
        let now = Instant::now();
        Self { now: Transfer::default(), started: now, paused: false, stopping: false, sample: (now, 0), rate: 0. }
    }
    fn update(&mut self, next: Transfer) {
        let elapsed = self.sample.0.elapsed().as_secs_f64();
        if elapsed >= 0.4 {
            let moved = next.bytes.0.saturating_sub(self.sample.1) as f64 / elapsed;
            self.rate = if self.rate == 0. { moved } else { self.rate * 0.7 + moved * 0.3 };
            self.sample = (Instant::now(), next.bytes.0);
        }
        self.now = next;
    }
    /// How much is done, from 0 to 1, by size where there is one.
    fn part(&self) -> f32 {
        let (done, total) = if self.now.bytes.1 > 0 { self.now.bytes } else { self.now.items };
        if total == 0 { 0. } else { (done as f64 / total as f64).clamp(0., 1.) as f32 }
    }
    fn title(&self, verb: &str) -> String {
        let (done, total) = self.now.items;
        if total > 1 {
            format!(
                "{verb} {} of {} items",
                super::interface::thousands(done.min(total) as usize),
                super::interface::thousands(total as usize)
            )
        } else if self.now.name.is_empty() {
            format!("{verb}…")
        } else {
            format!("{verb} {}", self.now.name)
        }
    }
    fn detail(&self) -> String {
        if self.stopping {
            return "Stopping…".into();
        }
        let (done, total) = self.now.bytes;
        let size = (total > 0).then(|| {
            format!("{} of {}", super::storage_view::human(done.min(total)), super::storage_view::human(total))
        });
        let tail = if self.paused {
            Some("Paused".to_string())
        } else {
            (self.rate >= 1024. && total > 0).then(|| format!("{}/s", super::storage_view::human(self.rate as u64)))
        };
        [size, tail].into_iter().flatten().collect::<Vec<_>>().join("  ·  ")
    }
}

impl Seek {
    pub(super) fn operation_progressed(&mut self, progress: Option<Progress>, window: &mut Window, cx: &mut Context<Self>) {
        match progress {
            None => {}
            Some(Progress::Points(done, total)) => {
                if self.transfer.is_none() {
                    self.message = Some(format!("Updating files: {done} of {total}"));
                }
            }
            Some(Progress::Transfer(next)) => {
                if self.transfer.is_none() {
                    // Nothing else may be reported for a while (one large
                    // file on a slow disk), so the pill's moment is timed.
                    cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor().timer(APPEAR).await;
                        let _ = this.update(cx, |_, cx| cx.notify());
                    })
                    .detach();
                }
                self.transfer.get_or_insert_with(Running::new).update(next);
            }
        }
    }

    pub(super) fn transfer_shown(&self) -> bool {
        self.transfer.as_ref().is_some_and(|t| t.started.elapsed() >= APPEAR)
    }

    pub(super) fn pause_transfer(&mut self, paused: bool, cx: &mut Context<Self>) {
        let Some(running) = &mut self.transfer else { return };
        running.paused = paused;
        // The wait is not part of the speed.
        running.sample = (Instant::now(), running.now.bytes.0);
        self.files.pause(paused);
        cx.notify();
    }

    pub(super) fn transfer_paused(&self) -> Option<bool> {
        self.transfer.as_ref().filter(|t| !t.stopping).map(|t| t.paused)
    }

    pub(super) fn transfer_view(&self, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let running = self.transfer.as_ref().filter(|_| self.transfer_shown())?;
        let verb = self.op_verbs.front().copied().unwrap_or("Working on");
        let title = running.title(verb);
        let detail = running.detail();
        let part = running.part();
        let paused = running.paused;
        let button = |id: &'static str, icon: &'static str, label: &'static str| {
            gpui_base::Button::new(id)
                .accessibility_label(label)
                .size(px(30.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(crate::tokens::RADIUS_CONTROL)
                .hover(move |s| s.bg(p.hover))
                .child(Icon::empty().path(icon).size(px(16.)))
        };
        let pill = crate::liquid::float(div(), p)
            .id("transfer")
            .role(Role::ProgressIndicator)
            .aria_label(format!("{title}, {}%", (part * 100.).round()))
            .occlude()
            .w(px(400.))
            .max_w(relative(0.94))
            .px(px(14.))
            .py(px(11.))
            .flex()
            .flex_col()
            .gap(px(9.))
            .rounded(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(crate::tokens::TEXT_BODY)
                                    .line_height(px(18.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(crate::tokens::TEXT_SMALL)
                                    .line_height(px(16.))
                                    .text_color(p.muted)
                                    .child(if detail.is_empty() { "Preparing…".into() } else { detail }),
                            ),
                    )
                    .when(!running.stopping, |row| {
                        row.child(
                            button(
                                "transfer-pause",
                                if paused { "seek/video-play.svg" } else { "seek/video-pause.svg" },
                                if paused { "Resume" } else { "Pause" },
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.pause_transfer(!paused, cx))),
                        )
                        .child(
                            button("transfer-stop", "icons/close.svg", "Stop").on_click(cx.listener(
                                |this, _, _, cx| {
                                    if let Some(running) = &mut this.transfer {
                                        running.stopping = true;
                                    }
                                    this.cancel_file_operations(cx);
                                },
                            )),
                        )
                    }),
            )
            .child(
                div()
                    .h(px(6.))
                    .w_full()
                    .rounded_full()
                    .overflow_hidden()
                    .map(|d| crate::liquid::groove(d, p))
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .map(|d| crate::liquid::filled(d, if paused { p.muted } else { p.accent }, p))
                            .w(relative(part)),
                    ),
            );
        Some(if self.motion_enabled {
            pill.with_animation("transfer-in", crate::motion::enter(), |pill, t| {
                pill.opacity(t).mt(px(8. * (1. - t)))
            })
            .into_any_element()
        } else {
            pill.into_any_element()
        })
    }
}

/// What an operation is doing, for its progress.
pub(super) fn verb(op: &crate::file_ops::Operation) -> &'static str {
    use crate::file_ops::Operation as Op;
    match op {
        Op::Copy { .. } => "Copying",
        Op::Move { .. } | Op::Organize { .. } | Op::GroupSelection { .. } => "Moving",
        Op::Paste { .. } => "Pasting",
        Op::Recycle { .. } => "Recycling",
        Op::DeletePermanently { .. } => "Deleting",
        _ => "Working on",
    }
}

#[cfg(test)]
mod tests {
    use super::{Running, Transfer};
    #[test]
    fn progress_reads_by_size_then_by_items() {
        let mut running = Running::new();
        assert_eq!(running.part(), 0.);
        running.update(Transfer { bytes: (0, 0), items: (3, 12), name: "a.txt".into() });
        assert_eq!(running.part(), 0.25);
        assert_eq!(running.title("Copying"), "Copying 3 of 12 items");
        running.update(Transfer { bytes: (512, 1024), items: (0, 1), name: "film.mp4".into() });
        assert_eq!(running.part(), 0.5);
        assert_eq!(running.title("Moving"), "Moving film.mp4");
        running.paused = true;
        assert!(running.detail().ends_with("Paused"));
    }
}
