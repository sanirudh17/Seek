//! Ask about files: a question about the selected files, answered by the
//! coding agent on this PC. Seek reads the files (see about.rs); the agent
//! only answers.
use super::*;
use gpui_component::menu::DropdownMenu as _;
use crate::about::{Picture, What};
use crate::agent_ask::{Helper, Stop};
use crate::appearance::Palette;
use crate::tokens::*;
use std::sync::atomic::AtomicBool;

/// Files one question can cover, and how much of their text is sent.
const FILES: usize = 6;
const TEXT: usize = 90_000;
/// Pictures one question can carry.
const PICTURES: usize = 8;

/// What a question about these files sends, said before it is sent.
fn sends(files: &[PathBuf], name: &str) -> String {
    let one = files.len() == 1;
    match crate::about::what(&files[0]) {
        _ if !one => format!("Asking sends what these files hold to {name}"),
        What::Program => format!("Asking sends this program's details to {name}, which can look it up on the web"),
        What::Picture => format!("Asking sends this picture to {name}"),
        What::Video => format!("Asking sends still frames of this video to {name}, not its sound"),
        What::Sound => format!("Asking sends this recording's details to {name}, not its sound"),
        What::Other => format!("Asking sends what this file holds to {name}"),
    }
}

struct Turn {
    question: SharedString,
    /// `None` while the agent is answering.
    answer: Option<Result<SharedString, SharedString>>,
}

pub(super) struct Ask {
    files: Vec<PathBuf>,
    typed: Entity<InputState>,
    turns: Vec<Turn>,
    /// What was left out of the text sent.
    note: Option<String>,
    stop: Option<Stop>,
    scroll: ScrollHandle,
    task: Task<()>,
    _subscription: Subscription,
}
impl Ask {
    fn answering(&self) -> bool {
        self.turns.last().is_some_and(|turn| turn.answer.is_none())
    }
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// What the agent is sent: what the files hold, what was said, the question.
fn prompt(
    files: &[PathBuf],
    said: &[(String, String)],
    question: &str,
    stop: &AtomicBool,
) -> Result<(String, Vec<Picture>, Option<String>), String> {
    let each = TEXT / files.len().max(1);
    let (mut prompt, mut cut, mut failed) = (String::new(), 0, vec![]);
    let mut pictures = vec![];
    for path in files {
        match crate::about::gather(path, each, (PICTURES / files.len().max(1)).max(1), stop) {
            Ok(about) => {
                cut += usize::from(about.short);
                let name = file_name(path);
                prompt.push_str(&format!("<file name={name:?}>\n{}\n</file>\n\n", about.text));
                pictures.extend(about.pictures.into_iter().map(|picture| Picture { caption: format!("{name}: {}", picture.caption), ..picture }));
            }
            Err(error) => failed.push((file_name(path), error)),
        }
    }
    if failed.len() == files.len() {
        return Err(failed.into_iter().next().map_or_else(|| "Nothing to read".into(), |(_, error)| error));
    }
    for (question, answer) in said {
        prompt.push_str(&format!("Earlier question: {question}\nYour answer: {answer}\n\n"));
    }
    prompt.push_str(&format!("Question: {question}"));
    let note = if let Some((name, _)) = failed.first() {
        Some(if failed.len() == 1 { format!("{name} could not be read") } else { format!("{} files could not be read", failed.len()) })
    } else {
        (cut > 0).then(|| format!("Only the first {} characters were read", super::interface::thousands(each)))
    };
    Ok((prompt, pictures, note))
}

/// The agent's answer about `files`, and what it was not given.
fn answer(
    helper: &Helper,
    files: &[PathBuf],
    said: &[(String, String)],
    question: &str,
    stop: &AtomicBool,
) -> Result<(String, Option<String>), String> {
    let (prompt, pictures, note) = prompt(files, said, question, stop)?;
    // Only programs, whose details are public, may be looked up: a search
    // could carry words out of a private document.
    let web = files.iter().all(|file| crate::about::what(file) == What::Program);
    let system = format!(
        "You answer questions about the files given, from their details, text and pictures. Say so when they don't hold the answer.{} Be brief; use Markdown lists or tables only when they help. {}",
        if web {
            " These are programs or installers: say in plain words what each one is, what it does and who makes it, and find its GitHub repository or official page, searching the web when you can. Give a link only when it matches the name and the maker, and say how sure you are; an unsigned file that claims a known maker is worth a warning."
        } else {
            ""
        },
        crate::agent_ask::DATA_ONLY
    );
    let with = crate::agent_ask::With { pictures: &pictures, web };
    crate::agent_ask::ask_with(helper, &system, &prompt, &with, None, stop).map(|answer| (answer, note))
}

impl Seek {
    /// Looks for the agents once, off the interface thread.
    pub(super) fn find_helpers(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().spawn(async { crate::agent_ask::helpers() }).await;
            let _ = this.update(cx, |this, cx| {
                this.helpers = Some(found);
                cx.notify();
            });
        })
        .detach();
    }
    /// The agent that answers: the one chosen, else the first there is.
    pub(super) fn helper(&self) -> Option<&Helper> {
        let found = self.helpers.as_ref()?;
        found.iter().find(|h| h.id == self.preferences.ask_agent).or_else(|| found.first())
    }
    /// Which agent answers, when there is a choice.
    pub(super) fn helper_choice(&self, id: &'static str, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let found = self.helpers.as_ref().filter(|found| found.len() > 1)?;
        let current = self.helper()?.id;
        let at = found.iter().position(|h| h.id == current).unwrap_or(0);
        let choices: Vec<(&'static str, &'static str)> = found.iter().map(|h| (h.id, h.name)).collect();
        let owner = cx.entity().downgrade();
        Some(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .child(super::agents_view::logo_of(current, 24., p))
                .child(
                    super::settings_view::choice_control(id, choices[at].1, p, cx)
                        .h(button_height())
                        .w(px(156.))
                        .dropdown_menu_with_anchor(gpui::Anchor::TopRight, move |menu, window, _| {
                            let mut menu = super::daily::menu_style(menu, window);
                            for (index, (agent, name)) in choices.iter().copied().enumerate() {
                                let owner = owner.clone();
                                menu = menu.item(
                                    gpui_component::menu::PopupMenuItem::element(move |_, _| {
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(super::agents_view::logo_of(agent, 22., p))
                                            .child(name)
                                    })
                                    .checked(index == at)
                                    .on_click(move |_, window, cx| {
                                        let _ = owner.update(cx, |this, cx| {
                                            this.preferences.ask_agent = agent.into();
                                            this.save_preferences(window, cx);
                                        });
                                    }),
                                );
                            }
                            menu
                        }),
                )
                .into_any_element(),
        )
    }

    pub(super) fn open_ask(&mut self, target: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let mut files = self.command_selection(target.as_ref(), cx);
        files.retain(|path| path.is_file());
        if files.is_empty() {
            self.message = Some("Select a file to ask about it.".into());
            cx.notify();
            return;
        }
        if files.len() > FILES {
            self.message = Some(format!("Select up to {FILES} files to ask about."));
            cx.notify();
            return;
        }
        self.find_helpers(cx);
        let typed = cx.new(|cx| {
            InputState::new(window, cx)
                .context_menu(false)
                .placeholder("Ask a question")
        });
        let subscription = cx.subscribe_in(&typed, window, |this, input, event, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                let question = input.read(cx).value().trim().to_string();
                this.send_ask(question, window, cx);
            }
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        typed.update(cx, |input, cx| input.focus(window, cx));
        self.ask = Some(Ask {
            files,
            typed,
            turns: vec![],
            note: None,
            stop: None,
            scroll: ScrollHandle::new(),
            task: Task::ready(()),
            _subscription: subscription,
        });
        cx.notify();
    }

    pub(super) fn close_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ask.take().is_some() {
            self.table.read(cx).focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    fn send_ask(&mut self, question: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(helper) = self.helper().cloned() else { return };
        let Some(ask) = &mut self.ask else { return };
        if question.is_empty() || ask.answering() {
            return;
        }
        let said: Vec<(String, String)> = ask
            .turns
            .iter()
            .rev()
            .filter_map(|t| Some((t.question.to_string(), t.answer.as_ref()?.as_ref().ok()?.to_string())))
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let files = ask.files.clone();
        let (guard, stop) = Stop::new();
        ask.stop = Some(guard);
        ask.turns.push(Turn { question: question.clone().into(), answer: None });
        ask.typed.update(cx, |input, cx| input.set_value("", window, cx));
        ask.scroll.scroll_to_bottom();
        let receive = crate::agent_ask::start(move || {
            answer(&helper, &files, &said, &question, &stop)
        });
        ask.task = cx.spawn(async move |this, cx| {
            let Ok(result) = receive.recv().await else { return };
            let _ = this.update(cx, |this, cx| {
                let Some(ask) = &mut this.ask else { return };
                ask.stop = None;
                if let Some(turn) = ask.turns.last_mut() {
                    turn.answer = Some(match result {
                        Ok((answer, note)) => {
                            ask.note = note;
                            // An image in an answer would be fetched from the
                            // web on sight; as a link it waits for a press.
                            Ok(answer.replace("![", "[").into())
                        }
                        Err(error) => Err(error.into()),
                    });
                }
                ask.scroll.scroll_to_bottom();
                cx.notify();
            });
        });
        cx.notify();
    }

    fn stop_ask(&mut self, cx: &mut Context<Self>) {
        if let Some(ask) = &mut self.ask {
            ask.stop = None;
            ask.task = Task::ready(());
            if ask.answering()
                && let Some(turn) = ask.turns.pop()
            {
                // The question comes back to be changed or sent again.
                self.ask_again = Some(turn.question);
            }
            cx.notify();
        }
    }

    pub(super) fn ask_view(&mut self, p: Palette, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let (Some(question), Some(ask)) = (self.ask_again.take(), &self.ask) {
            ask.typed.update(cx, |input, cx| input.set_value(question, window, cx));
        }
        let Some(ask) = &self.ask else { return div().into_any_element() };
        let title: SharedString = match ask.files.as_slice() {
            [one] => format!("Ask about {}", file_name(one)).into(),
            many => format!("Ask about {} files", many.len()).into(),
        };
        let helper = self.helper().map(|h| h.name);
        let missing = self.helpers.as_ref().is_some_and(|found| found.is_empty());
        let answering = ask.answering();
        let body: AnyElement = if missing {
            div()
                .py(px(20.))
                .text_size(TEXT_BODY)
                .line_height(px(20.))
                .text_color(p.muted)
                .child("Answers come from a coding agent on this PC, such as Claude Code, Codex or Gemini CLI. Install one and sign in, then open this again.")
                .into_any_element()
        } else if ask.turns.is_empty() {
            div().into_any_element()
        } else {
            let mut list = div()
                .id("ask-turns")
                .max_h((window.viewport_size().height - px(300.)).max(px(160.)))
                .overflow_y_scroll()
                .track_scroll(&ask.scroll)
                .flex()
                .flex_col()
                .gap(px(18.));
            for (index, turn) in ask.turns.iter().enumerate() {
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(TEXT_BODY)
                                .line_height(px(20.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(turn.question.clone()),
                        )
                        .child(match &turn.answer {
                            None => div()
                                .text_size(TEXT_BODY)
                                .line_height(px(21.))
                                .text_color(p.muted)
                                .child(format!("{} is reading…", helper.unwrap_or("Your agent")))
                                .into_any_element(),
                            Some(Err(error)) => div()
                                .text_size(TEXT_BODY)
                                .line_height(px(21.))
                                .text_color(p.tints.orange)
                                .child(error.clone())
                                .into_any_element(),
                            Some(Ok(answer)) => {
                                let copy = answer.to_string();
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .w_full()
                                            .text_size(TEXT_BODY)
                                            .line_height(px(21.))
                                            .child(gpui_base::TextView::markdown(("ask-answer", index), answer.clone()).selectable(true)),
                                    )
                                    .child(
                                        Button::new(("ask-copy", index))
                                            .ghost()
                                            .h(px(26.))
                                            .px(px(8.))
                                            // Its word starts where the answer's do.
                                            .ml(px(-8.))
                                            .rounded(RADIUS_CONTROL)
                                            .accessibility_label("Copy answer")
                                            .child(super::interface::button_text("Copy"))
                                            .on_click(move |_, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                                            }),
                                    )
                                    .into_any_element()
                            }
                        }),
                );
            }
            list.into_any_element()
        };
        let note: SharedString = match (&ask.note, helper) {
            (Some(note), _) => note.clone().into(),
            (None, Some(name)) => sends(&ask.files, name).into(),
            (None, None) => "".into(),
        };
        let empty = ask.typed.read(cx).value().trim().is_empty();
        let field = (!missing).then(|| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().child(Input::new(&ask.typed).min_h(FIELD_HEIGHT)))
                .child(if answering {
                    super::settings_view::control("ask-stop", "Stop", p, cx)
                        .h(FIELD_HEIGHT)
                        .on_click(cx.listener(|this, _, _, cx| this.stop_ask(cx)))
                } else {
                    super::settings_view::control("ask-send", "Ask", p, cx)
                        .h(FIELD_HEIGHT)
                        .disabled(empty || helper.is_none())
                        .on_click(cx.listener(|this, _, window, cx| {
                            let question = this.ask.as_ref().map(|ask| ask.typed.read(cx).value().trim().to_string());
                            this.send_ask(question.unwrap_or_default(), window, cx);
                        }))
                })
        });
        let choice = self.helper_choice("ask-agent", p, cx);
        div()
            .id("ask-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .id("ask")
                    .role(Role::Dialog)
                    .aria_label(title.clone())
                    .w(px(600.))
                    .max_w(relative(0.94))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .rounded(RADIUS_CARD)
                    .bg(crate::appearance::modal_surface(p))
                    .border_1()
                    .border_color(crate::appearance::float_edge(p))
                    .shadow(crate::liquid::float_shadow(p))
                    .text_color(p.text)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(TEXT_TITLE)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .children(choice),
                    )
                    .child(body)
                    .children(field)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(TEXT_SMALL)
                                    .line_height(px(16.))
                                    .text_color(p.muted)
                                    .child(note),
                            )
                            .child(
                                super::settings_view::control("ask-close", "Close", p, cx)
                                    .on_click(cx.listener(|this, _, window, cx| this.close_ask(window, cx))),
                            ),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    /// Asks every agent here about each file in `SEEK_ASK_FILES` (`|` between).
    #[test]
    #[ignore = "asks the agents installed here"]
    fn installed_agents_know_any_file() {
        let Ok(files) = std::env::var("SEEK_ASK_FILES") else { return };
        let only = std::env::var("SEEK_ASK_AGENT").unwrap_or_default();
        std::thread::scope(|scope| {
            for helper in crate::agent_ask::helpers().into_iter().filter(|h| only.is_empty() || h.id == only) {
                for file in files.split('|') {
                    let helper = helper.clone();
                    scope.spawn(move || {
                        let started = std::time::Instant::now();
                        let stop = std::sync::atomic::AtomicBool::new(false);
                        let answer = super::answer(&helper, &[file.into()], &[], "What is this file?", &stop);
                        println!("== {} | {file} | {} s\n{answer:?}\n", helper.name, started.elapsed().as_secs());
                    });
                }
            }
        });
    }
}
