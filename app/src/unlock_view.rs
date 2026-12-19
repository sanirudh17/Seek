//! "What's using this?": the programs holding the chosen files open, from
//! the Windows Restart Manager (unlock.rs), each with an End button.
use super::*;
use crate::unlock::Locker;

pub(super) enum Found {
    Checking,
    Ready { lockers: Vec<Locker>, capped: bool },
    Failed(String),
}

pub(super) struct Unlock {
    pub paths: Vec<PathBuf>,
    pub found: Found,
    /// The last End that Windows refused, or a note after ending.
    pub note: Option<String>,
    pub busy: bool,
    pub generation: u64,
    pub root: FocusHandle,
    pub close: FocusHandle,
    pub refresh: FocusHandle,
    pub end_all: FocusHandle,
    pub rows: Vec<FocusHandle>,
    pub restore: Option<FocusHandle>,
}

fn title_for(paths: &[PathBuf]) -> String {
    match paths {
        [one] => format!(
            "What's using {}?",
            one.file_name()
                .map(|n| format!("\"{}\"", n.to_string_lossy()))
                .unwrap_or_else(|| one.to_string_lossy().trim_start_matches(r"\\?\").to_owned())
        ),
        many => format!("What's using these {} items?", many.len()),
    }
}

impl Seek {
    /// Opens the list for `paths` and starts checking at once.
    pub(super) fn open_unlock(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let close = cx.focus_handle();
        self.unlock = Some(Unlock {
            paths,
            found: Found::Checking,
            note: None,
            busy: false,
            generation: 0,
            root: cx.focus_handle(),
            close: close.clone(),
            refresh: cx.focus_handle(),
            end_all: cx.focus_handle(),
            rows: vec![],
            restore: window.focused(cx),
        });
        window.focus(&close, cx);
        self.check_unlock(window, cx);
    }

    fn check_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(unlock) = self.unlock.as_mut() else { return };
        unlock.generation = unlock.generation.wrapping_add(1);
        unlock.busy = true;
        let generation = unlock.generation;
        let paths = unlock.paths.clone();
        let job = cx.background_executor().spawn(async move {
            let (files, capped) = crate::unlock::files_of(&paths);
            crate::unlock::lockers(&files).map(|lockers| (lockers, capped))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(unlock) = this.unlock.as_mut().filter(|u| u.generation == generation) else {
                    return;
                };
                unlock.busy = false;
                unlock.found = match result {
                    Ok((lockers, capped)) => {
                        unlock.rows = lockers.iter().map(|_| cx.focus_handle()).collect();
                        Found::Ready { lockers, capped }
                    }
                    Err(error) => Found::Failed(error),
                };
                // The End button that had the keyboard may be gone with its
                // program; the keyboard stays in the dialog, on Close, so
                // Escape and Tab still reach it.
                if !this.unlock_focus_order().iter().any(|f| f.is_focused(window))
                    && let Some(unlock) = this.unlock.as_ref()
                {
                    window.focus(&unlock.close, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Ends the chosen programs (those that may be ended), then checks again.
    fn end_lockers(&mut self, which: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(unlock) = self.unlock.as_mut() else { return };
        let Found::Ready { lockers, .. } = &unlock.found else { return };
        if unlock.busy {
            return;
        }
        let chosen: Vec<Locker> = match which {
            Some(i) => lockers.get(i).cloned().into_iter().collect(),
            None => lockers.iter().filter(|l| l.can_end()).cloned().collect(),
        };
        if chosen.is_empty() {
            return;
        }
        crate::metrics::interaction("unlock_end", serde_json::json!({ "programs": chosen.len() }));
        unlock.busy = true;
        unlock.note = None;
        let job = cx.background_executor().spawn(async move {
            let errors: Vec<String> = chosen.iter().filter_map(|l| crate::unlock::end(l).err()).collect();
            // Windows lets go of the files a moment after the process ends.
            std::thread::sleep(std::time::Duration::from_millis(300));
            errors
        });
        cx.spawn_in(window, async move |this, cx| {
            let errors = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(unlock) = this.unlock.as_mut() {
                    unlock.note = (!errors.is_empty()).then(|| errors.join(". "));
                    this.check_unlock(window, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn close_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(unlock) = self.unlock.take() {
            if let Some(focus) = unlock.restore {
                window.focus(&focus, cx);
            }
            cx.notify();
        }
    }

    /// Every focusable control in order: each End, then Check again, End
    /// all and Close.
    fn unlock_focus_order(&self) -> Vec<FocusHandle> {
        let Some(unlock) = self.unlock.as_ref() else { return vec![] };
        let mut order = vec![];
        if let Found::Ready { lockers, .. } = &unlock.found {
            for (row, locker) in unlock.rows.iter().zip(lockers) {
                if locker.can_end() {
                    order.push(row.clone());
                }
            }
            order.push(unlock.refresh.clone());
            if lockers.iter().filter(|l| l.can_end()).count() > 1 {
                order.push(unlock.end_all.clone());
            }
        } else {
            order.push(unlock.refresh.clone());
        }
        order.push(unlock.close.clone());
        order
    }

    pub(super) fn unlock_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(unlock) = self.unlock.as_ref() else { return };
        if !event.is_held {
            match event.keystroke.key.as_str() {
                "escape" => self.close_unlock(window, cx),
                "tab" | "down" | "up" | "left" | "right" => {
                    let order = self.unlock_focus_order();
                    let at = order.iter().position(|f| f.is_focused(window));
                    let back = event.keystroke.modifiers.shift || matches!(event.keystroke.key.as_str(), "up" | "left");
                    let next = match (at, back) {
                        (None, _) => 0,
                        (Some(i), false) => (i + 1) % order.len(),
                        (Some(i), true) => (i + order.len() - 1) % order.len(),
                    };
                    if let Some(focus) = order.get(next) {
                        window.focus(focus, cx);
                    }
                }
                "enter" | "space" | " " => {
                    if unlock.close.is_focused(window) {
                        self.close_unlock(window, cx);
                    } else if unlock.refresh.is_focused(window) {
                        self.check_unlock(window, cx);
                    } else if unlock.end_all.is_focused(window) {
                        self.end_lockers(None, window, cx);
                    } else if let Some(i) = unlock.rows.iter().position(|f| f.is_focused(window)) {
                        self.end_lockers(Some(i), window, cx);
                    }
                }
                _ => {}
            }
        }
        cx.stop_propagation();
    }

    pub(super) fn unlock_view(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(unlock) = self.unlock.as_ref() else {
            return div().into_any_element();
        };
        let p = crate::appearance::palette(&self.preferences, cx);
        let mut surface = p.sheet;
        surface.a = if self.preferences.glass { 0.8 } else { 1. };
        let title = title_for(&unlock.paths);
        let button = |id: ElementId, label: &'static str, focus: &FocusHandle, danger: bool| {
            let focused = focus.is_focused(window);
            let b = gpui_base::Button::new(id)
                .accessibility_label(label)
                .track_focus(focus)
                .h(px(28.))
                .px_3()
                .rounded(px(8.))
                .border_1();
            if danger {
                b.border_color(if focused { p.text } else { rgb(0xb42318).into() })
                    .bg(rgb(0xb42318))
                    .text_color(rgb(0xffffff))
                    .hover(|s| s.bg(rgb(0xc73325)))
                    .child(interface::button_text(label))
            } else {
                b.border_color(if focused { p.muted } else { p.line })
                    .bg(p.control)
                    .text_color(p.text)
                    .hover(|s| s.bg(p.control_hover))
                    .child(interface::button_text(label))
            }
        };
        let status: Option<String> = match &unlock.found {
            Found::Checking => Some("Checking…".into()),
            Found::Failed(error) => Some(error.clone()),
            Found::Ready { lockers, capped } if lockers.is_empty() => Some(if *capped {
                format!(
                    "Nothing has the first {} files open. The folder holds more than that; choose a smaller one to check the rest.",
                    interface::thousands(crate::unlock::MAX_FILES)
                )
            } else if unlock.paths.len() == 1 {
                "Nothing has it open. It's free to move, rename or delete.".into()
            } else {
                "Nothing has them open. They're free to move, rename or delete.".into()
            }),
            Found::Ready { .. } => None,
        };
        let mut list = div()
            .id("unlock-list")
            .min_h_0()
            .max_h(px(280.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1();
        let mut endable = 0;
        if let Found::Ready { lockers, .. } = &unlock.found {
            for (i, locker) in lockers.iter().enumerate() {
                let detail = locker.note().unwrap_or_else(|| {
                    locker
                        .program
                        .as_ref()
                        .map(|p| p.to_string_lossy().trim_start_matches(r"\\?\").to_owned())
                        .unwrap_or_else(|| format!("Process {}", locker.pid))
                });
                let mut row = div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_2()
                    .py(px(6.))
                    .rounded(px(8.))
                    .bg(p.text.opacity(0.04))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(13.)).text_color(p.text).truncate().child(locker.name.clone()))
                            .child(div().text_size(px(11.)).text_color(p.muted).truncate().child(detail)),
                    );
                if locker.can_end() {
                    endable += 1;
                    let focus = unlock.rows.get(i).cloned().unwrap_or_else(|| unlock.close.clone());
                    row = row.child(
                        button(("unlock-end", i).into(), "End", &focus, false)
                            .flex_none()
                            .on_click(cx.listener(move |this, _, window, cx| this.end_lockers(Some(i), window, cx))),
                    );
                }
                list = list.child(row);
            }
        }
        let mut actions = div().flex().items_center().justify_end().gap_2().flex_shrink_0();
        if endable > 0 {
            actions = actions.child(
                div()
                    .flex_1()
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .child("Unsaved work in a program you end is lost."),
            );
        }
        actions = actions.child(
            button("unlock-refresh".into(), "Check again", &unlock.refresh, false)
                .on_click(cx.listener(|this, _, window, cx| this.check_unlock(window, cx))),
        );
        if endable > 1 {
            actions = actions.child(
                button("unlock-end-all".into(), "End all", &unlock.end_all, true)
                    .on_click(cx.listener(|this, _, window, cx| this.end_lockers(None, window, cx))),
            );
        }
        actions = actions.child(
            button("unlock-close".into(), "Close", &unlock.close, false)
                .on_click(cx.listener(|this, _, window, cx| this.close_unlock(window, cx))),
        );
        let panel = div()
            .id("unlock-surface")
            .role(Role::Group)
            .aria_label(title.clone())
            .occlude()
            .w(px(480.))
            .max_w((window.viewport_size().width - px(40.)).max(px(0.)))
            .max_h((window.viewport_size().height - px(40.)).max(px(0.)))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .rounded(px(14.))
            .border_1()
            .border_color(crate::appearance::modal_border(p))
            .bg(surface)
            .text_color(p.text)
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(title),
            )
            .when_some(status, |panel, status| {
                panel.child(div().text_size(px(12.)).text_color(p.muted).child(status))
            })
            .when(endable > 0 || matches!(&unlock.found, Found::Ready { lockers, .. } if !lockers.is_empty()), |panel| {
                panel.child(list)
            })
            .when_some(unlock.note.clone(), |panel, note| {
                panel.child(div().text_size(px(12.)).text_color(p.tints.orange).child(note))
            })
            .child(actions);
        gpui_base::Dialog::new(cx)
            .focus_handle(unlock.root.clone())
            .close_on_escape(false)
            .close_on_backdrop_press(false)
            .on_ok(|_, _, _| false)
            .backdrop(div().absolute().inset_0().occlude().bg(rgba(0x00000088)))
            .popup(panel)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::title_for;
    use std::path::PathBuf;
    #[test]
    fn the_title_names_one_item_or_counts_several() {
        assert_eq!(title_for(&[PathBuf::from(r"C:\a\Report.docx")]), "What's using \"Report.docx\"?");
        assert_eq!(
            title_for(&[PathBuf::from(r"C:\a\x"), PathBuf::from(r"C:\a\y")]),
            "What's using these 2 items?"
        );
    }
}
