//! Cleanup suggestions on the Storage page (Phase 9.2): one list, each line
//! saying what happens to those files, and a bar floating over the page with
//! the space the ticked ones give back. Nothing is looked
//! for until Find suggestions is chosen, and nothing moves until a reviewed
//! list is confirmed. Caches, temporary files and build folders are deleted
//! in place (they rebuild on their own); models, unfinished downloads and old
//! installers go to the Recycle Bin through the journaled file operations, so
//! Ctrl+Z puts them back.
use super::*;
use crate::cleanup::{Action, Busy, Report, Suggestion};
use gpui_component::checkbox::Checkbox;
use std::sync::{Mutex, atomic::AtomicBool};

/// Formats the last Cleanup check time with day context so overnight or
/// multi-day sessions always show when suggestions were gathered.
fn format_checked_at(
    at: chrono::DateTime<chrono::Local>,
    now: chrono::DateTime<chrono::Local>,
) -> String {
    use chrono::Datelike;
    let time = at.format("%H:%M");
    let at_date = at.date_naive();
    let now_date = now.date_naive();
    if at_date == now_date {
        format!("today at {time}")
    } else if at_date + chrono::Days::new(1) == now_date {
        format!("yesterday at {time}")
    } else {
        format!("{} {} at {time}", at.format("%b"), at.day())
    }
}

#[derive(Default)]
pub(super) struct Cleanup {
    report: Option<Report>,
    /// When the last look finished, for "Checked today at HH:MM".
    checked_at: Option<chrono::DateTime<chrono::Local>>,
    /// Monotonic timestamp of the last completed look, for staleness checks.
    checked_instant: Option<Instant>,
    /// True once items have been deleted or recycled since the last look, so
    /// returning to Storage refreshes Cleanup suggestions automatically.
    dirty_since_look: bool,
    looking: bool,
    /// What is being checked right now.
    stage: Arc<Mutex<String>>,
    /// The suggestion under review.
    open: Option<usize>,
    /// Items the person unticked in the open review.
    unticked: std::collections::HashSet<PathBuf>,
    /// Groups the person unticked (by title): left out of Clean up.
    skipped_groups: std::collections::HashSet<String>,
    /// A deletion running now, or the last one's result.
    removal: Option<Removal>,
    /// "Clean up all" was pressed once and waits for its confirmation.
    confirm_all: bool,
    /// Items the last move sent to the Recycle Bin (offers Undo, since
    /// Ctrl+Z belongs to the file list).
    moved: Option<usize>,
    cancel: Option<Arc<AtomicBool>>,
    task: Option<Task<()>>,
}

/// A deletion of cache folders (or emptying the Recycle Bin) running in the background.
pub(super) struct Removal {
    progress: Arc<crate::cleanup::Progress>,
    cancel: Arc<AtomicBool>,
    running: bool,
    stopped: bool,
    recycle_bin: bool,
    /// What stayed because a program was using it: its size and a line
    /// naming the programs.
    left: Option<(u64, String)>,
}

/// The programs in `busy`, each once: "Microsoft Edge and Dia".
fn users(busy: &[Busy]) -> String {
    let mut names: Vec<&str> = vec![];
    for b in busy {
        if !names.contains(&b.program.as_str()) {
            names.push(&b.program);
        }
    }
    // Named ones first; "another program" says the least.
    names.sort_by_key(|n| *n == "another program");
    match names.as_slice() {
        [] => String::new(),
        [one] => one.to_string(),
        [one, two] => format!("{one} and {two}"),
        [one, two, rest @ ..] => {
            format!("{one}, {two} and {} more", rest.len())
        }
    }
}

/// What happens to a group's files, as its line in the list says it.
fn outcome(suggestion: &Suggestion) -> &'static str {
    match (suggestion.action, suggestion.title.as_str()) {
        (Action::EmptyRecycleBin, _) => "Gone for good",
        (Action::Recycle, _) => "To the Recycle Bin",
        (_, "Developer caches" | "Browser caches") => "Downloads again",
        (_, title) if title.contains("uild folders") => "Rebuilt on next build",
        (_, "Old temporary files" | "Leftover installer files" | "Crash dumps, error reports and logs" | "App logs") => {
            "Not needed again"
        }
        _ => "Rebuilds itself",
    }
}

/// Files their apps make again come first, then the person's own, then the
/// Recycle Bin; within each, the biggest first.
fn arrange(suggestions: &mut [Suggestion]) {
    let order = |action: Action| match action {
        Action::Delete => 0,
        Action::Recycle => 1,
        Action::EmptyRecycleBin => 2,
    };
    suggestions.sort_by(|a, b| {
        order(a.action).cmp(&order(b.action)).then_with(|| b.bytes().cmp(&a.bytes()))
    });
}

fn on_drive(path: &std::path::Path, drive: &std::path::Path) -> bool {
    let plain = |p: &std::path::Path| p.to_string_lossy().trim_start_matches(r"\\?\").to_lowercase();
    plain(path).starts_with(&plain(drive))
}

impl Seek {
    /// Bytes on `drive` the ticked cleanup frees the moment it runs. What
    /// goes to the Recycle Bin frees nothing until that is emptied.
    pub(super) fn cleanup_frees(&self, drive: &std::path::Path) -> u64 {
        if self.cleanup.looking {
            return 0;
        }
        self.suggestions()
            .iter()
            .filter(|s| s.action == Action::Delete && !self.cleanup.skipped_groups.contains(&s.title))
            .flat_map(|s| &s.items)
            .filter(|(path, _)| on_drive(path, drive) && !self.cleanup.unticked.contains(path))
            .map(|(_, bytes)| bytes)
            .sum()
    }

    /// Something went to the Recycle Bin from this page.
    pub(super) fn cleanup_changed(&mut self, cx: &mut Context<Self>) {
        self.cleanup.dirty_since_look = true;
        self.refresh_recycle_bin(cx);
    }

    /// The bar over the page while anything is ticked: what the drive has
    /// free now and would have, then the confirmation in the same place.
    pub(super) fn cleanup_bar(
        &self,
        p: crate::appearance::Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use super::storage_view::human;
        use crate::tokens::*;
        let state = &self.cleanup;
        let busy = state.removal.as_ref().is_some_and(|r| r.running);
        if state.looking || busy {
            return None;
        }
        let page = self.storage_page.as_ref()?;
        let (mut count, mut deleted, mut recycled) = (0usize, 0u64, 0u64);
        for suggestion in self.suggestions() {
            if suggestion.action == Action::EmptyRecycleBin || state.skipped_groups.contains(&suggestion.title) {
                continue;
            }
            for (path, bytes) in &suggestion.items {
                if state.unticked.contains(path) {
                    continue;
                }
                count += 1;
                if suggestion.action == Action::Delete {
                    deleted += bytes;
                } else {
                    recycled += bytes;
                }
            }
        }
        if count == 0 {
            return None;
        }
        let frees = self.cleanup_frees(&page.drive);
        let free = self.places.capacity.get(&page.drive).map(|c| c.free);
        let asking = state.confirm_all;
        let headline: AnyElement = if asking {
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(format!("Clear {count} {}?", if count == 1 { "item" } else { "items" }))
                .into_any_element()
        } else if let Some(free) = free.filter(|_| frees > 0) {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().text_color(p.muted).child(format!("{} free", human(free))))
                .child(
                    Icon::new(gpui_component_assets::IconName::ArrowRight).size(px(14.)).text_color(p.muted),
                )
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("{} free", human(free.saturating_add(frees)))),
                )
                .into_any_element()
        } else {
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(format!("{count} {} ticked", if count == 1 { "item" } else { "items" }))
                .into_any_element()
        };
        let detail = if asking {
            match (deleted > 0, recycled > 0) {
                (true, true) => "Caches and logs are deleted; your own files go to the Recycle Bin. Files in use are left.",
                (true, false) => "These are deleted, not recycled. Files in use are left.",
                _ => "These go to the Recycle Bin. Ctrl+Z puts them back.",
            }
            .to_string()
        } else if recycled > 0 && deleted > 0 {
            format!("{} more once the Recycle Bin is emptied", human(recycled))
        } else if recycled > 0 {
            format!("{} frees up once the Recycle Bin is emptied", human(recycled))
        } else if free.is_none() || frees == 0 {
            // The headline is the count here: another drive's space.
            format!("{} frees up right away", human(deleted))
        } else {
            format!("{count} {} ticked", if count == 1 { "item" } else { "items" })
        };
        let primary = Button::new("cleanup-clear")
            .h(px(32.))
            .px(px(16.))
            .rounded(RADIUS_CONTROL)
            .map(|b| crate::liquid::button(b, crate::liquid::Pane::Main, p, cx))
            .disabled(self.files_pending != 0)
            .child(super::interface::button_text(if asking {
                "Clear now".to_string()
            } else {
                format!("Clear {}", human(deleted + recycled))
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                if asking {
                    this.clean_selected(window, cx);
                } else {
                    this.cleanup.confirm_all = true;
                    cx.notify();
                }
            }));
        let bar = crate::liquid::float(div(), p)
            .id("cleanup-bar")
            .role(Role::Status)
            .occlude()
            .h(px(56.))
            .max_w_full()
            .pl(px(18.))
            .pr(px(12.))
            .rounded(px(16.))
            .flex()
            .items_center()
            .gap(px(24.))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .text_size(TEXT_BODY)
                    .line_height(px(18.))
                    .child(headline)
                    .child(
                        div()
                            .truncate()
                            .text_size(TEXT_SMALL)
                            .line_height(px(16.))
                            .text_color(p.muted)
                            .child(detail),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .flex_shrink_0()
                    .when(asking, |d| {
                        d.child(
                            super::settings_view::control("cleanup-clear-cancel", "Cancel", p, cx)
                                .h(px(32.))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.cleanup.confirm_all = false;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(primary),
            );
        let bar = if self.motion_enabled {
            bar.with_animation("cleanup-bar-in", crate::motion::enter(), |bar, t| {
                bar.opacity(t).mt(px(8. * (1. - t)))
            })
            .into_any_element()
        } else {
            bar.into_any_element()
        };
        Some(
            div()
                .absolute()
                .bottom(px(16.))
                .left_0()
                .right_0()
                .px_4()
                .flex()
                .justify_center()
                .child(bar)
                .into_any_element(),
        )
    }

    fn find_cleanup(&mut self, cx: &mut Context<Self>) {
        let engine = crate::backend::ENGINE.get().cloned();
        if let Some(cancel) = &self.cleanup.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let stage = Arc::new(Mutex::new("Starting".to_string()));
        self.cleanup.cancel = Some(cancel.clone());
        self.cleanup.stage = stage.clone();
        self.cleanup.looking = true;
        self.cleanup.confirm_all = false;
        self.cleanup.moved = None;
        self.cleanup.open = None;
        self.cleanup.unticked.clear();
        self.cleanup.skipped_groups.clear();
        if self.cleanup.removal.as_ref().is_some_and(|r| !r.running) {
            self.cleanup.removal = None;
        }
        let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default());
        let job = cx.background_executor().spawn(async move {
            let say = |text: &str| {
                if let Ok(mut s) = stage.lock() {
                    *s = text.to_string();
                }
            };
            say("Projects");
            let repositories: Vec<PathBuf> = crate::worktrees::find_on_disk(&home, &cancel)
                .into_iter()
                .filter_map(|g| g.parent().map(std::path::Path::to_path_buf))
                .collect();
            crate::cleanup::suggest(engine.as_ref(), &home, &repositories, &cancel, say)
        });
        self.cleanup.task = Some(cx.spawn(async move |this, cx| {
            let mut report = job.await;
            arrange(&mut report.suggestions);
            let _ = this.update(cx, |this, cx| {
                // The person's own files are only offered: ticking them is
                // their choice. Caches start ticked.
                this.cleanup.skipped_groups = report
                    .suggestions
                    .iter()
                    .filter(|s| s.action == Action::Recycle)
                    .map(|s| s.title.clone())
                    .collect();
                this.cleanup.report = Some(report);
                this.cleanup.checked_at = Some(chrono::Local::now());
                this.cleanup.checked_instant = Some(Instant::now());
                this.cleanup.dirty_since_look = false;
                this.cleanup.looking = false;
                this.cleanup.cancel = None;
                // The bar adds to what is free now, not when the page opened.
                this.refresh_capacity(cx);
                cx.notify();
            });
        }));
        // Redraw the progress line while looking; nothing ticks afterwards.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(200))
                    .await;
                let looking = this
                    .update(cx, |this, cx| {
                        cx.notify();
                        this.cleanup.looking
                    })
                    .unwrap_or(false);
                if !looking {
                    return;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn stop_cleanup(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = &self.cleanup.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
        cx.notify();
    }

    fn suggestions(&self) -> &[Suggestion] {
        self.cleanup
            .report
            .as_ref()
            .map_or(&[], |r| r.suggestions.as_slice())
    }

    /// The ticked items of one suggestion.
    fn ticked(&self, suggestion: &Suggestion) -> Vec<PathBuf> {
        suggestion
            .items
            .iter()
            .map(|(p, _)| p.clone())
            .filter(|p| !self.cleanup.unticked.contains(p))
            .collect()
    }

    fn clean_suggestion(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(suggestion) = self.suggestions().get(index) else {
            return;
        };
        let paths = self.ticked(suggestion);
        let (delete, recycle) = if suggestion.action == Action::Delete {
            (paths, vec![])
        } else {
            (vec![], paths)
        };
        let title = suggestion.title.clone();
        self.clean(delete, recycle, window, cx);
        self.keep_unsent(&[title]);
        self.cleanup.open = None;
        self.cleanup.unticked.clear();
        cx.notify();
    }

    /// Every ticked group's ticked items: caches deleted, the person's own
    /// files to the Recycle Bin (the Recycle Bin itself has its own button).
    fn clean_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cleanup.confirm_all = false;
        let mut delete = vec![];
        let mut recycle = vec![];
        let mut done = vec![];
        for suggestion in self.suggestions() {
            if suggestion.action == Action::EmptyRecycleBin
                || self.cleanup.skipped_groups.contains(&suggestion.title)
            {
                continue;
            }
            let paths = self.ticked(suggestion);
            done.push(suggestion.title.clone());
            if suggestion.action == Action::Delete {
                delete.extend(paths);
            } else {
                recycle.extend(paths);
            }
        }
        self.clean(delete, recycle, window, cx);
        self.keep_unsent(&done);
        self.cleanup.open = None;
        self.cleanup.unticked.clear();
        cx.notify();
    }

    /// Takes what was sent off the list. What the person unticked, or a
    /// program is using, stays on it.
    fn keep_unsent(&mut self, titles: &[String]) {
        let unticked = &self.cleanup.unticked;
        if let Some(report) = &mut self.cleanup.report {
            for suggestion in report.suggestions.iter_mut().filter(|s| titles.contains(&s.title)) {
                suggestion.items.retain(|(path, _)| unticked.contains(path));
                if !suggestion.items.is_empty() {
                    // They were left out on purpose: the next Clear must not take them.
                    self.cleanup.skipped_groups.insert(suggestion.title.clone());
                }
            }
            report
                .suggestions
                .retain(|s| !titles.contains(&s.title) || !s.items.is_empty() || !s.busy.is_empty());
        }
    }

    /// Puts back on the list what a deletion couldn't take.
    fn keep_left(&mut self, from: &[Suggestion], left: Vec<Busy>) {
        let Some(report) = &mut self.cleanup.report else { return };
        for busy in left {
            let Some(group) = from.iter().find(|s| s.items.iter().any(|(p, _)| *p == busy.path)) else { continue };
            match report.suggestions.iter_mut().find(|s| s.title == group.title) {
                Some(listed) => {
                    if !listed.busy.iter().any(|b| b.path == busy.path) {
                        listed.busy.push(busy);
                    }
                }
                None => report.suggestions.push(Suggestion {
                    items: vec![],
                    busy: vec![busy],
                    ..group.clone()
                }),
            }
        }
        arrange(&mut report.suggestions);
    }

    fn clean(&mut self, delete: Vec<PathBuf>, recycle: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if !recycle.is_empty() {
            let count = recycle.len();
            let pending_before = self.files_pending;
            self.run_file_op(crate::file_ops::Operation::Recycle { paths: recycle }, window, cx);
            if self.files_pending > pending_before {
                self.cleanup.moved = Some(count);
                self.cleanup.dirty_since_look = true;
                // Clear any stale finished "Emptied Recycle Bin" notice now that
                // new items are moving into the Recycle Bin.
                if self
                    .cleanup
                    .removal
                    .as_ref()
                    .is_some_and(|r| !r.running && r.recycle_bin)
                {
                    self.cleanup.removal = None;
                }
                self.refresh_recycle_bin(cx);
            }
        }
        if delete.is_empty() || self.cleanup.removal.as_ref().is_some_and(|r| r.running) {
            return;
        }
        self.cleanup.dirty_since_look = true;
        let progress = Arc::new(crate::cleanup::Progress::default());
        let cancel = Arc::new(AtomicBool::new(false));
        self.cleanup.removal = Some(Removal {
            progress: progress.clone(),
            cancel: cancel.clone(),
            running: true,
            stopped: false,
            recycle_bin: false,
            left: None,
        });
        let job = cx.background_executor().spawn({
            let progress = progress.clone();
            async move {
                crate::cleanup::delete(&delete, &cancel, &progress);
                let left = crate::cleanup::left(&delete);
                crate::cleanup::tell_index(&delete);
                left
            }
        });
        // The groups as they were, to put back what stays.
        let groups: Vec<Suggestion> = self.suggestions().to_vec();
        cx.spawn(async move |this, cx| {
            let left = job.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(removal) = &mut this.cleanup.removal {
                    removal.running = false;
                    removal.left = (!left.is_empty() && !removal.stopped)
                        .then(|| (left.iter().map(|b| b.bytes).sum(), users(&left)));
                }
                this.keep_left(&groups, left);
                // Storage's numbers and drive capacity include what was just freed.
                this.refresh_capacity(cx);
                if let Some(page) = &this.storage_page {
                    let scope = page.scope.clone();
                    this.measure_storage_again(scope, cx);
                }
                cx.notify();
            });
        })
        .detach();
        // Redraw the progress about five times a second while it runs.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(200)).await;
                let running = this
                    .update(cx, |this, cx| {
                        cx.notify();
                        this.cleanup.removal.as_ref().is_some_and(|r| r.running)
                    })
                    .unwrap_or(false);
                if !running {
                    return;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn stop_removal(&mut self, cx: &mut Context<Self>) {
        if let Some(removal) = &mut self.cleanup.removal {
            removal.cancel.store(true, Ordering::Relaxed);
            removal.stopped = true;
        }
        cx.notify();
    }

    /// Called whenever the user navigates back to Storage so Cleanup
    /// suggestions never stay frozen with stale results or old finished
    /// deletion banners across tab switches or overnight sessions.
    pub(super) fn sync_cleanup_on_storage_open(&mut self, cx: &mut Context<Self>) {
        // Clear finished one-shot result banners from an earlier Storage visit
        // (never interrupt an in-flight deletion or Recycle Bin empty).
        if self.cleanup.removal.as_ref().is_some_and(|r| !r.running) {
            self.cleanup.removal = None;
        }
        self.cleanup.moved = None;
        if self.cleanup.looking || self.cleanup.removal.as_ref().is_some_and(|r| r.running) {
            return;
        }
        let Some(report) = &self.cleanup.report else {
            return;
        };
        let now_local = chrono::Local::now();
        let day_changed = self
            .cleanup
            .checked_at
            .is_some_and(|at| at.date_naive() != now_local.date_naive());
        let age = self
            .cleanup
            .checked_instant
            .map_or(std::time::Duration::MAX, |t| t.elapsed());
        let stale = self.cleanup.dirty_since_look
            || day_changed
            || age >= std::time::Duration::from_secs(300)
            || (report.suggestions.is_empty() && age >= std::time::Duration::from_secs(30));
        if stale {
            self.find_cleanup(cx);
        } else {
            // Fast (<5ms) Recycle Bin sync so items deleted in other tabs or
            // Explorer show up immediately without waiting for a full cache scan.
            self.refresh_recycle_bin_now(cx);
        }
    }

    /// Immediate single-shot Recycle Bin size check used when reopening Storage.
    fn refresh_recycle_bin_now(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let bytes = cx
                .background_executor()
                .spawn(async { crate::cleanup::recycle_bin_bytes() })
                .await
                .unwrap_or(0);
            let _ = this.update(cx, |this, cx| {
                if let Some(report) = &mut this.cleanup.report {
                    let prev = report
                        .suggestions
                        .iter()
                        .find(|s| s.action == Action::EmptyRecycleBin)
                        .map(Suggestion::bytes)
                        .unwrap_or(0);
                    if prev != bytes {
                        report
                            .suggestions
                            .retain(|s| s.action != Action::EmptyRecycleBin);
                        if bytes > 0 {
                            report.suggestions.push(Suggestion {
                                title: "Recycle Bin".into(),
                                detail: "Everything already moved to the Recycle Bin on all drives; the space is freed when it is emptied".into(),
                                note: None,
                                action: Action::EmptyRecycleBin,
                                items: vec![],
                                total: Some(bytes),
                                busy: vec![],
                            });
                            report
                                .suggestions
                                .sort_by_key(|s| std::cmp::Reverse(s.bytes()));
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// The Recycle Bin's size once a move has had time to land, so the
    /// space waiting there shows with its Empty button.
    pub(super) fn refresh_recycle_bin(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            // Wait quickly for the queued Recycle/Undo file op to finish (up to 30s).
            for _ in 0..120 {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                let busy = this
                    .update(cx, |this, _| this.files_pending != 0)
                    .unwrap_or(false);
                if !busy {
                    break;
                }
            }
            // Brief settle so Windows finishes flushing `$I*` metadata, with one retry if 0.
            let mut bytes = 0u64;
            for wait_ms in [250u64, 750u64] {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(wait_ms))
                    .await;
                bytes = cx
                    .background_executor()
                    .spawn(async { crate::cleanup::recycle_bin_bytes() })
                    .await
                    .unwrap_or(0);
                if bytes > 0 {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                if bytes > 0
                    && this
                        .cleanup
                        .removal
                        .as_ref()
                        .is_some_and(|r| !r.running && r.recycle_bin)
                {
                    this.cleanup.removal = None;
                }
                if let Some(report) = &mut this.cleanup.report {
                    report.suggestions.retain(|s| s.action != Action::EmptyRecycleBin);
                    if bytes > 0 {
                        report.suggestions.push(Suggestion {
                            title: "Recycle Bin".into(),
                            detail: "Everything already moved to the Recycle Bin on all drives; the space is freed when it is emptied".into(),
                            note: None,
                            action: Action::EmptyRecycleBin,
                            items: vec![],
                            total: Some(bytes),
                            busy: vec![],
                        });
                        report
                            .suggestions
                            .sort_by_key(|s| std::cmp::Reverse(s.bytes()));
                    }
                }
                this.refresh_capacity(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks before emptying the Recycle Bin, in Seek's own dialog.
    fn ask_empty_recycle_bin(&mut self, bytes: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.cleanup.removal.as_ref().is_some_and(|r| r.running) {
            return;
        }
        let cancel = cx.focus_handle();
        let delete = cx.focus_handle();
        self.permanent_delete = Some(super::permanent_delete::Confirmation {
            paths: vec![],
            empty_recycle_bin: Some(bytes),
            root: cx.focus_handle(),
            cancel,
            delete: delete.clone(),
            restore: window.focused(cx),
        });
        window.focus(&delete, cx);
        cx.notify();
    }

    /// Called from the confirmation once accepted. Shows immediate progress,
    /// prevents duplicate concurrent runs, and refreshes drive capacity.
    pub(super) fn empty_recycle_bin(&mut self, cx: &mut Context<Self>) {
        if self.cleanup.removal.as_ref().is_some_and(|r| r.running) {
            return;
        }
        let progress = Arc::new(crate::cleanup::Progress::default());
        let cancel = Arc::new(AtomicBool::new(false));
        self.cleanup.removal = Some(Removal {
            progress: progress.clone(),
            cancel: cancel.clone(),
            running: true,
            stopped: false,
            recycle_bin: true,
            left: None,
        });
        self.cleanup.open = None;
        let job = cx.background_executor().spawn({
            let progress = progress.clone();
            let cancel = cancel.clone();
            async move { crate::cleanup::empty_recycle_bin_with_progress(&cancel, &progress) }
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                let stopped = this.cleanup.removal.as_ref().is_some_and(|r| r.stopped);
                if let Some(removal) = &mut this.cleanup.removal {
                    removal.running = false;
                }
                match result {
                    Ok(()) => {
                        if !stopped
                            && let Some(report) = &mut this.cleanup.report
                        {
                            report
                                .suggestions
                                .retain(|s| s.action != Action::EmptyRecycleBin);
                        }
                        this.cleanup.open = None;
                        this.message = Some(if stopped {
                            "Stopped emptying the Recycle Bin.".into()
                        } else {
                            "Emptied the Recycle Bin.".into()
                        });
                    }
                    Err(error) => {
                        this.message = Some(format!("Couldn't empty the Recycle Bin: {error}"))
                    }
                }
                this.refresh_capacity(cx);
                if let Some(page) = &this.storage_page {
                    let scope = page.scope.clone();
                    this.measure_storage_again(scope, cx);
                }
                cx.notify();
            });
        })
        .detach();
        // Redraw live Recycle Bin emptying progress ~5 times a second while running.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(200))
                    .await;
                let running = this
                    .update(cx, |this, cx| {
                        cx.notify();
                        this.cleanup.removal.as_ref().is_some_and(|r| r.running)
                    })
                    .unwrap_or(false);
                if !running {
                    return;
                }
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn cleanup_section(
        &self,
        p: crate::appearance::Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use super::storage_view::human;
        use crate::tokens::*;
        let state = &self.cleanup;
        let action = if state.looking {
            super::settings_view::control("stop-cleanup", "Stop", p, cx)
                .h(button_height())
                .on_click(cx.listener(|this, _, _, cx| this.stop_cleanup(cx)))
        } else {
            super::settings_view::control(
                "find-cleanup",
                if state.report.is_some() {
                    "Look again"
                } else {
                    "Look for space"
                },
                p,
                cx,
            )
            .h(button_height())
            .on_click(cx.listener(|this, _, _, cx| this.find_cleanup(cx)))
        };
        let status = if state.looking {
            let stage = state.stage.lock().map(|s| s.clone()).unwrap_or_default();
            Some(format!("Checking {}…", stage.to_lowercase()))
        } else {
            state.report.as_ref().map(|report| {
                let total: u64 = report.suggestions.iter().map(Suggestion::bytes).sum();
                let when_stamp = state
                    .checked_at
                    .map(|t| format_checked_at(t, chrono::Local::now()))
                    .unwrap_or_default();
                let when = when_stamp;
                let mut line = if total == 0 {
                    format!("Checked {when}")
                } else {
                    format!("{} to free · checked {when}", human(total))
                };
                if let Some(why) = &report.stopped {
                    line = format!("{why} · {line}");
                }
                line
            })
        };
        let busy = state.removal.as_ref().is_some_and(|r| r.running);
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(TEXT_BODY)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Space you can clear"),
                    )
                    .children(status.map(|s| {
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(TEXT_SMALL)
                            .text_color(p.muted)
                            .child(s)
                    })),
            )
            .child(action);
        let surface = || {
            div()
                .flex()
                .flex_col()
                .rounded(RADIUS_CARD)
                .overflow_hidden()
                .border_1()
                .border_color(p.text.opacity(0.1))
                .bg(p.settings_card)
        };
        // What just happened, or is happening, above what is left to clear.
        let mut card = surface();
        let noted = state.moved.is_some() || state.removal.is_some();
        let row = |id: ElementId| {
            div()
                .id(id)
                .h(px(48.))
                .px_4()
                .flex()
                .items_center()
                .gap_3()
        };
        if let Some(count) = state.moved {
            card = card.child(
                div()
                    .px_4()
                    .py_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .border_b_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(TEXT_SMALL)
                            .child(format!("Moved {count} to the Recycle Bin. Look again to see what's left.")),
                    )
                    .child(
                        div().flex_shrink_0().child(
                            super::settings_view::control("cleanup-undo", "Undo", p, cx)
                                .h(button_height())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.cleanup.moved = None;
                                    this.file_action(super::daily::Action::UndoRename, None, window, cx);
                                    this.refresh_recycle_bin(cx);
                                    cx.notify();
                                })),
                        ),
                    ),
            );
        }
        if let Some(removal) = &state.removal {
            use std::sync::atomic::Ordering::Relaxed;
            let listed = removal.progress.listed.load(Relaxed);
            let files = removal.progress.files.load(Relaxed);
            let bytes = removal.progress.bytes.load(Relaxed);
            let skipped = removal.progress.skipped.load(Relaxed);
            let listing = removal.progress.listing.load(Relaxed);
            let fraction = if listed == 0 { 0. } else { (files + skipped) as f32 / listed as f32 };
            let line = if removal.running && listing {
                if removal.recycle_bin {
                    format!(
                        "Emptying Recycle Bin… finding items ({})",
                        super::interface::thousands(listed as usize)
                    )
                } else {
                    format!("Finding files… {}", super::interface::thousands(listed as usize))
                }
            } else if removal.running {
                if removal.recycle_bin && listed == 0 {
                    "Emptying Recycle Bin…".to_string()
                } else {
                    format!(
                        "{} {} of {} files · {} freed",
                        if removal.recycle_bin {
                            "Emptying Recycle Bin…"
                        } else {
                            "Deleting…"
                        },
                        super::interface::thousands((files + skipped) as usize),
                        super::interface::thousands(listed as usize),
                        human(bytes)
                    )
                }
            } else if removal.recycle_bin && files == 0 && !removal.stopped {
                "Emptied the Recycle Bin.".to_string()
            } else {
                let mut line = format!(
                    "{} {} · {} files deleted",
                    if removal.stopped {
                        "Stopped. Freed"
                    } else if removal.recycle_bin {
                        "Emptied Recycle Bin · freed"
                    } else {
                        "Freed"
                    },
                    human(bytes),
                    super::interface::thousands(files as usize)
                );
                if let Some((bytes, users)) = &removal.left {
                    line.push_str(&format!(" · {} left, in use by {users}", human(*bytes)));
                } else if skipped > 0 {
                    line.push_str(&format!(" · {} in use or protected were left", super::interface::thousands(skipped as usize)));
                }
                if let Some(free) = self
                    .storage_page
                    .as_ref()
                    .and_then(|page| self.places.capacity.get(&page.drive))
                    .map(|c| c.free)
                {
                    line.push_str(&format!(" · {} free now", human(free)));
                }
                line
            };
            card = card.child(
                div()
                    .px_4()
                    .py_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .border_b_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(div().flex_1().min_w_0().text_size(TEXT_SMALL).child(line))
                            .when(removal.running, |d| {
                                d.child(
                                    div().flex_shrink_0().child(
                                        super::settings_view::control("cleanup-stop-removal", "Stop", p, cx)
                                            .h(button_height())
                                            .on_click(cx.listener(|this, _, _, cx| this.stop_removal(cx))),
                                    ),
                                )
                            }),
                    )
                    .when(removal.running, |d| {
                        d.child(
                            div()
                                .h(px(6.))
                                .w_full()
                                .rounded(px(3.))
                                .overflow_hidden()
                                .map(|d| crate::liquid::groove(d, p))
                                .child(
                                    div()
                                        .h_full()
                                        .rounded(px(3.))
                                        .w(relative(fraction.clamp(0., 1.)))
                                        .map(|d| crate::liquid::filled(d, p.accent, p)),
                                ),
                        )
                    }),
            );
        }
        let list = self.suggestions();
        let mut body = div().flex().flex_col().gap_3();
        if noted {
            body = body.child(card);
        }
        let quiet = if state.looking && list.is_empty() {
            Some(("Looking for space", "Caches, old installers, leftovers and the Recycle Bin.".to_string()))
        } else if state.report.is_none() && !state.looking {
            Some((
                "Find what you don't need",
                "Caches, old installers, leftovers and the Recycle Bin. You choose what goes.".to_string(),
            ))
        } else if list.is_empty() {
            Some(("Nothing to clear", "There is nothing worth clearing right now.".to_string()))
        } else {
            None
        };
        if let Some((title, text)) = quiet {
            body = body.child(surface().child(super::storage_view::invitation("seek/clean.svg", title, text, p)));
        }
        // Two lists by what happens to the files: the ones apps make again,
        // and the person's own. The Recycle Bin has a line of its own.
        let mut lists: Vec<AnyElement> = vec![];
        for (action, title) in [(Action::Delete, "Comes back when needed"), (Action::Recycle, "Your files, to the Recycle Bin")] {
            let group: Vec<(usize, &Suggestion)> =
                list.iter().enumerate().filter(|(_, s)| s.action == action).collect();
            if group.is_empty() {
                continue;
            }
            let total: u64 = group.iter().map(|(_, s)| s.bytes()).sum();
            let largest = group.iter().map(|(_, s)| s.bytes()).max().unwrap_or(1).max(1);
            let mut rows = div().p(px(6.)).flex().flex_col();
            for (index, suggestion) in group {
                rows = rows.child(self.cleanup_row(index, suggestion, largest, busy, p, cx));
            }
            lists.push(
                div()
                    .flex_1()
                    .min_w(px(330.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .h(button_height())
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(div().min_w_0().truncate().text_size(TEXT_SMALL).text_color(p.muted).child(title))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .font_family(FONT_MONO)
                                    .text_size(TEXT_SMALL)
                                    .text_color(p.muted)
                                    .child(human(total)),
                            ),
                    )
                    .child(surface().child(rows))
                    .into_any_element(),
            );
        }
        if !lists.is_empty() {
            body = body.child(div().flex().flex_wrap().items_start().gap_4().children(lists));
        }
        let mut slim = surface();
        let mut slim_rows = 0;
        let line_icon = |path: &'static str| Icon::empty().path(path).size(px(17.)).text_color(p.muted);
        if let Some(bin) = list.iter().find(|s| s.action == Action::EmptyRecycleBin) {
            let bytes = bin.bytes();
            let emptying = state.removal.as_ref().is_some_and(|r| r.running && r.recycle_bin);
            slim_rows += 1;
            slim = slim.child(
                row("cleanup-bin".into())
                    .child(line_icon("icons/trash.svg"))
                    .child(div().flex_1().min_w_0().text_size(TEXT_BODY).child("Recycle Bin"))
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_family(FONT_MONO)
                            .text_size(TEXT_SMALL)
                            .text_color(p.muted)
                            .child(human(bytes)),
                    )
                    .child(
                        super::settings_view::control("open-recycle-bin", "Open", p, cx)
                            .h(button_height())
                            .on_click(|_, _, cx| cx.open_url("shell:RecycleBinFolder")),
                    )
                    .child(
                        super::settings_view::control(
                            "empty-recycle-bin",
                            if emptying { "Emptying…" } else { "Empty…" },
                            p,
                            cx,
                        )
                        .h(button_height())
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, window, cx| this.ask_empty_recycle_bin(bytes, window, cx))),
                    ),
            );
        }
        // What Windows itself can clean (needs its own permissions).
        if state.report.is_some() {
            slim = slim.child(
                row("cleanup-windows".into())
                    .when(slim_rows > 0, |d| d.border_t_1().border_color(p.line))
                    .child(line_icon("icons/settings.svg"))
                    .child(div().flex_1().min_w_0().text_size(TEXT_BODY).child("Windows updates and system files"))
                    .child(
                        super::settings_view::control("open-storage-sense", "Open Windows settings", p, cx)
                            .h(button_height())
                            .on_click(|_, _, cx| cx.open_url("ms-settings:storagepolicies")),
                    ),
            );
            body = body.child(slim);
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().px_1().child(header))
                .child(body)
                .into_any_element(),
        )
    }

    /// One group: its tick, its name over what becomes of it, its size with a
    /// wash showing its share of the largest, and its files when opened.
    fn cleanup_row(
        &self,
        index: usize,
        suggestion: &Suggestion,
        largest: u64,
        busy: bool,
        p: crate::appearance::Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use super::storage_view::human;
        use crate::tokens::*;
        let state = &self.cleanup;
        let open = state.open == Some(index);
        let bytes = suggestion.bytes();
        let title = suggestion.title.clone();
        let included = !state.skipped_groups.contains(&title);
        let detail = SharedString::from(suggestion.detail.clone());
        // Something to do first, such as closing a browser, comes before what
        // becomes of the files.
        let held: u64 = suggestion.busy.iter().map(|b| b.bytes).sum();
        let empty = suggestion.items.is_empty() && suggestion.total.is_none();
        // Which programs to close is said by name; other notes still matter.
        let note = suggestion.note.as_ref().filter(|note| !note.contains("skipped"));
        let (second, ask) = if held > 0 {
            (format!("{} in use by {}. Close it, then look again", human(held), users(&suggestion.busy)), true)
        } else if let Some(note) = note {
            (note.clone(), true)
        } else {
            (outcome(suggestion).to_string(), false)
        };
        let line = div()
            .id(("cleanup", index))
            .relative()
            .h(px(48.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(11.))
            .rounded(RADIUS_CONTROL)
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(2.))
                    .bottom(px(2.))
                    .w(relative((bytes as f32 / largest as f32).clamp(0., 1.)))
                    .min_w(px(2.))
                    .rounded(RADIUS_CONTROL)
                    .bg(p.accent.opacity(if included { 0.10 } else { 0.04 })),
            )
            .child(
                Checkbox::new(("cleanup-group", index))
                    .checked(included && !empty)
                    .disabled(empty)
                    .accessibility_label(title.clone())
                    .on_click(cx.listener({
                        let title = title.clone();
                        move |this, _: &bool, _, cx| {
                            if !this.cleanup.skipped_groups.remove(&title) {
                                this.cleanup.skipped_groups.insert(title.clone());
                            }
                            cx.notify();
                        }
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().truncate().text_size(TEXT_BODY).line_height(px(18.)).child(title))
                    .child(
                        div()
                            .truncate()
                            .text_size(TEXT_CAPTION)
                            .line_height(px(15.))
                            .text_color(if ask { p.tints.orange } else { p.muted })
                            .child(second),
                    ),
            )
            .child(div().flex_shrink_0().font_family(FONT_MONO).text_size(TEXT_SMALL).child(human(bytes)))
            .child(
                Icon::new(if open {
                    gpui_component_assets::IconName::ChevronUp
                } else {
                    gpui_component_assets::IconName::ChevronDown
                })
                .size(px(13.))
                .text_color(p.muted),
            )
            .when(!detail.is_empty(), |d| {
                d.tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(detail.clone()).build(window, cx))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.cleanup.open = if this.cleanup.open == Some(index) { None } else { Some(index) };
                cx.notify();
            }));
        if !open {
            return line.into_any_element();
        }
        let mut review = div()
            .id(("cleanup-review", index))
            .max_h(px(280.))
            .overflow_y_scroll()
            .px(px(10.))
            .flex()
            .flex_col();
        let (mut chosen, mut count) = (0u64, 0usize);
        for (item, (path, bytes)) in suggestion.items.iter().enumerate() {
            let ticked = !state.unticked.contains(path);
            if ticked {
                chosen += bytes;
                count += 1;
            }
            let toggle = path.clone();
            let whole = SharedString::from(path.to_string_lossy().into_owned());
            review = review.child(
                div()
                    .id(("cleanup-item-row", item))
                    .h(px(30.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(11.))
                    .child(
                        Checkbox::new(("cleanup-item", index * 10_000 + item))
                            .checked(ticked)
                            .accessibility_label(whole.clone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.cleanup.unticked.remove(&toggle) {
                                    this.cleanup.unticked.insert(toggle.clone());
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(TEXT_SMALL)
                            .child(super::storage_view::trail(path)),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_family(FONT_MONO)
                            .text_size(TEXT_SMALL)
                            .text_color(p.muted)
                            .child(human(*bytes)),
                    )
                    .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(whole.clone()).build(window, cx)),
            );
        }
        // What a program is using: shown, never offered.
        for (item, held) in suggestion.busy.iter().enumerate() {
            let whole = SharedString::from(held.path.to_string_lossy().into_owned());
            review = review.child(
                div()
                    .id(("cleanup-busy-row", item))
                    .h(px(30.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(11.))
                    .text_size(TEXT_SMALL)
                    .text_color(p.muted)
                    .child(Checkbox::new(("cleanup-busy", index * 10_000 + item)).checked(false).disabled(true))
                    .child(div().flex_1().min_w_0().truncate().child(super::storage_view::trail(&held.path)))
                    .child(div().flex_shrink_0().text_color(p.tints.orange).child(format!("In use by {}", held.program)))
                    .child(div().flex_shrink_0().font_family(FONT_MONO).child(human(held.bytes)))
                    .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(whole.clone()).build(window, cx)),
            );
        }
        let delete = suggestion.action == Action::Delete;
        div()
            .flex()
            .flex_col()
            .child(line)
            .child(review)
            .child(
                div().px(px(10.)).py(px(8.)).flex().justify_end().child(
                    Button::new(("cleanup-recycle", index))
                        .h(button_height())
                        .px_3()
                        .rounded(RADIUS_CONTROL)
                        .map(|b| crate::liquid::button(b, crate::liquid::Pane::Main, p, cx))
                        .disabled(count == 0 || self.files_pending != 0 || busy)
                        .child(super::interface::button_text(if delete {
                            format!("Delete {count} · {}", human(chosen))
                        } else {
                            format!("Recycle {count} · {}", human(chosen))
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| this.clean_suggestion(index, window, cx))),
                ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, Busy, Suggestion, arrange, format_checked_at, on_drive, outcome, users};
    use chrono::{Local, TimeZone};

    #[test]
    fn format_checked_at_includes_day_context() {
        let now = Local.with_ymd_and_hms(2026, 11, 27, 14, 20, 0).unwrap();
        let today = Local.with_ymd_and_hms(2026, 11, 27, 13, 15, 0).unwrap();
        let yesterday = Local.with_ymd_and_hms(2026, 11, 26, 21, 5, 0).unwrap();
        let earlier = Local.with_ymd_and_hms(2026, 11, 20, 9, 30, 0).unwrap();

        assert_eq!(format_checked_at(today, now), "today at 13:15");
        assert_eq!(format_checked_at(yesterday, now), "yesterday at 21:05");
        assert_eq!(format_checked_at(earlier, now), "Nov 20 at 09:30");
    }

    fn group(title: &str, action: Action, bytes: u64) -> Suggestion {
        Suggestion {
            title: title.into(),
            detail: String::new(),
            note: None,
            action,
            items: vec![],
            total: Some(bytes),
            busy: vec![],
        }
    }

    #[test]
    fn the_programs_holding_files_are_named_once() {
        let held = |program: &str| Busy { path: "x".into(), bytes: 1, program: program.into() };
        assert_eq!(users(&[held("Microsoft Edge"), held("Microsoft Edge")]), "Microsoft Edge");
        assert_eq!(users(&[held("another program"), held("Dia")]), "Dia and another program");
        assert_eq!(users(&[held("Dia"), held("Slack"), held("Zed"), held("Code")]), "Dia, Slack and 2 more");
    }

    #[test]
    fn what_rebuilds_itself_comes_before_the_persons_own_files() {
        let mut all = vec![
            group("Recycle Bin", Action::EmptyRecycleBin, 900),
            group("Old installers in Downloads", Action::Recycle, 800),
            group("App caches", Action::Delete, 10),
            group("Developer caches", Action::Delete, 50),
        ];
        arrange(&mut all);
        let titles: Vec<_> = all.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["Developer caches", "App caches", "Old installers in Downloads", "Recycle Bin"]);
    }

    #[test]
    fn each_line_says_what_happens() {
        let says = |title, action| outcome(&group(title, action, 1));
        assert_eq!(says("Developer caches", Action::Delete), "Downloads again");
        assert_eq!(says("Build folders in old projects", Action::Delete), "Rebuilt on next build");
        assert_eq!(says("App caches", Action::Delete), "Rebuilds itself");
        assert_eq!(says("Downloaded AI models", Action::Recycle), "To the Recycle Bin");
        assert_eq!(says("Recycle Bin", Action::EmptyRecycleBin), "Gone for good");
    }

    #[test]
    fn a_path_is_matched_to_its_drive_however_it_is_spelled() {
        use std::path::Path;
        assert!(on_drive(Path::new(r"\\?\c:\Users\a"), Path::new(r"C:\")));
        assert!(!on_drive(Path::new(r"D:\a"), Path::new(r"C:\")));
    }
}
