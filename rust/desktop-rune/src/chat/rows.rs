//! The rows of a transcript: messages, tool calls, plans, thinking and requests (`ChatPage.tsx`).

use std::rc::Rc;

use rune::{El, ScrollSpec, Tx, col, el, row};

use super::Request;
use super::questions::questions_of;
use super::timeline::{self, Entry, Item, What};
use crate::app::App;
use crate::icons;
use crate::theme::{BODY, CAPTION, CONTROL, LABEL, RADIUS, RADIUS_LG, Theme, weight};
use crate::ui::{self, Size, Ui, Variant, glyph, label, spinner};
use crate::wire::{Activity, Conversation, Message, Turn};
use crate::ui::Scrolls as _;

/// Where a transcript is, which decides how its messages look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Look {
    Chat,
    /// A bot's chat: both sides write in bubbles, and a running turn's steps stay out of it.
    Bot,
    /// A bot's task, in the narrow rail.
    Task,
}

/// How much of a tool call's output is shown.
const OUTPUT_CHARS: usize = 4000;

/// Draws rows for one chat.
pub struct Rows<'a> {
    pub(super) app: &'a App,
    pub(super) t: &'a Rc<Theme>,
    pub(super) chat: &'a str,
    /// The window it is in, for what opens over it.
    pub(super) window: &'a str,
    pub(super) look: Look,
    /// What its scrolling column is named after: the chat, or a sub-agent in it.
    pub(super) column: &'a str,
    /// The chat's agent by name.
    pub agent: String,
}

impl<'a> Rows<'a> {
    pub fn new(app: &'a App, ui: &'a Ui, chat: &'a str, look: Look) -> Self {
        Self::with(app, &ui.t, &ui.window, chat, look)
    }

    pub fn with(app: &'a App, t: &'a Rc<Theme>, window: &'a str, chat: &'a str, look: Look) -> Self {
        let bot = crate::bots::agent_name(app, chat).map(str::to_owned);
        let agent = bot.unwrap_or_else(|| app.data.session(chat).map_or_else(|| "Claude Code".into(), super::agent_name));
        Self { app, t, chat, window, look, column: chat, agent }
    }

    /// An entry without the rows it opens to, which follow it in the list.
    pub fn head(&self, c: &Conversation, entry: &Entry) -> El {
        match entry {
            Entry::Item(item) => self.item(c, item),
            Entry::Tools { key, items } => self.tool_group(c, key, items),
            Entry::Work { key, items } => self.work(c, key, items),
            Entry::Files { key, turn, files } => self.turn_files(key, &c.turns[*turn].id, files),
        }
    }

    pub fn item(&self, c: &Conversation, item: &Item) -> El {
        match item.what {
            What::Message(i) if c.messages[i].role == "user" => self.user_message(&c.messages[i]),
            What::Message(i) => self.answer(&c.messages[i]),
            What::TurnEnd(i) => self.turn_end(&c.turns[i]),
            What::Activity(i) => self.step(&c.activities[i]),
        }
    }

    // ── Messages ──

    fn user_message(&self, m: &Message) -> El {
        let t = self.t;
        let mut out = col().w_full().gap(if self.look == Look::Bot { 6.0 } else { 12.0 }).items_end();
        let images = m.content.iter().flatten().filter(|c| c.kind == "image").count();
        if images > 0 {
            out = out.child(self.message_images(m, images));
        }
        let files = m.files.as_deref().unwrap_or_default();
        if !files.is_empty() {
            let chips = files.iter().map(|f| super::files::file_chip(t, &f.name, f.size, None).key(format!("file-{}", f.id)));
            out = out.child(row().role("list").label("Files").max_w_frac(0.85).flex_wrap().justify_end().gap(6.0).children(chips));
        }
        if !m.text.trim().is_empty() || (images == 0 && files.is_empty()) {
            let (fill, ink) = if self.look == Look::Bot { (t.primary, t.on_primary) } else { (t.card, t.text) };
            out = out.child(bubble().fill(fill).child(label(&m.text, BODY, ink).wrap_anywhere().selectable(true)));
        }
        out
    }

    fn answer(&self, m: &Message) -> El {
        let session = self.app.data.session(self.chat);
        // A plain chat and a bot have nowhere to show a file.
        let files = session.is_some_and(|s| !s.is_plain()) && self.look == Look::Chat;
        let text = super::markdown::view(self.app, self.t, &format!("{}/{}", self.chat, m.id), &m.text, files.then_some(self.chat), m.streaming);
        match self.look {
            Look::Bot if m.text.trim().is_empty() => el(),
            Look::Bot => col().w_full().items_start().child(bubble().fill(self.t.card).child(text)),
            _ => text,
        }
    }

    fn turn_end(&self, turn: &Turn) -> El {
        let t = self.t;
        if turn.state == "failed" {
            let why = turn.error_message.as_deref().filter(|m| !m.is_empty()).unwrap_or("This turn failed.");
            return self.note(glyph(&icons::CIRCLE_ALERT, 14.0, t.danger), why, t.danger).role("alert");
        }
        let what = match (turn.failure_code.as_deref(), turn.state.as_str()) {
            (Some("DAEMON_RESTARTED"), _) => "Stopped when the daemon restarted",
            (_, "interrupted") => "Stopped",
            _ => "Cancelled",
        };
        self.note(glyph(&icons::SQUARE, 12.0, t.muted), what, t.muted)
    }

    /// A mark and a sentence beside it.
    fn note(&self, mark: El, words: &str, ink: rune::Color) -> El {
        row()
            .w_full()
            .gap(8.0)
            .items_start()
            .child(row().h(19.0).center_y().child(mark))
            .child(label(words, LABEL, ink).wrap_anywhere().grow(1.0).shrink().selectable(true))
    }

    // ── What opens ──

    pub(super) fn toggler(&self, key: &str) -> impl Fn(&mut App, &mut Tx) + 'static {
        let (chat, key, viewport) = (self.chat.to_owned(), key.to_owned(), super::transcript::viewport_key(self.window, self.column));
        move |app, tx| {
            app.chat.toggle(&chat, &key);
            // Opened at the end of the chat, it unfolds down from its row instead of pushing the row up.
            tx.release_stick_bottom(viewport.clone());
        }
    }

    /// The line that opens and closes what is under it.
    fn summary(&self, key: &str, name: &str, open: bool, chevron: bool) -> El {
        let t = self.t;
        let line = row()
            .key("toggle")
            .role("button")
            .label(name.to_owned())
            .expanded(open)
            .focusable(true)
            .w_full()
            .gap(8.0)
            .center_y()
            .radius(4.0)
            .hover_group()
            .on_press(self.toggler(key));
        if !chevron {
            return line;
        }
        line.child(glyph(if open { &icons::CHEVRON_DOWN } else { &icons::CHEVRON_RIGHT }, 14.0, t.muted).group_color(t.text))
    }

    /// A finished turn's tools, thinking and notes behind one line.
    fn work(&self, c: &Conversation, key: &str, items: &[Item]) -> El {
        let open = self.app.chat.is_open(self.chat, key);
        let name = timeline::work_label(c, items);
        self.summary(key, &name, open, true).gap(6.0).child(label(&name, LABEL, self.t.muted).group_color(self.t.text))
    }

    /// Tool calls made back to back, as one row. While one runs, the row names it, so the work still
    /// reads as it happens.
    fn tool_group(&self, c: &Conversation, key: &str, items: &[Item]) -> El {
        let t = self.t;
        let calls = || items.iter().filter_map(|i| if let What::Activity(a) = i.what { c.activities.get(a) } else { None });
        let current = calls().rfind(|a| matches!(a.status.as_str(), "running" | "pending"));
        let status = match current {
            Some(_) => "running",
            None if calls().any(|a| a.status == "failed") => "failed",
            None => "completed",
        };
        let open = self.app.chat.is_open(self.chat, key);
        let name = format!("{} tool calls", items.len());
        self.summary(key, &name, open, true)
            .child(label(&name, LABEL, t.muted).group_color(t.text))
            .child(label(current.map_or("", |a| a.summary.as_str()), LABEL, t.passive).truncate().grow(1.0).shrink())
            .child(self.status(status))
    }

    // ── Steps ──

    /// One step, marked for a moment after a jump to it.
    pub fn step(&self, a: &Activity) -> El {
        let out = col().w_full();
        let out = match self.app.chat.flash.as_ref().filter(|f| f.chat == self.chat && f.activity == a.id) {
            Some(f) => out.child(
                el().key(format!("flash-{}", f.turn))
                    .pin(Some(-6.0), Some(-2.0), Some(-6.0), Some(-2.0))
                    .radius(RADIUS)
                    .fill(self.t.active)
                    .sequence(super::transcript::fade()),
            ),
            None => out,
        };
        out.child(self.activity(a))
    }

    fn activity(&self, a: &Activity) -> El {
        let t = self.t;
        match a.activity_kind.as_str() {
            "approval" => self.approval(a),
            "system" => self.note(glyph(&icons::INFO, 14.0, t.muted), &a.summary, t.muted).role("note"),
            "plan" => self.plan(a),
            "reasoning" => {
                let thought = a.detail.as_ref().and_then(|d| d.text.as_deref()).map(str::trim).filter(|s| !s.is_empty()).unwrap_or(&a.summary);
                self.note(glyph(&icons::BRAIN, 14.0, if a.status == "running" { t.working } else { t.muted }), thought, t.muted)
            }
            _ => self.tool(a),
        }
    }

    fn status(&self, status: &str) -> El {
        let t = self.t;
        let (mark, name) = match status {
            "running" | "pending" => (spinner(t, 12.0, t.working), "Running"),
            "completed" | "resolved" => (glyph(&icons::CHECK, 12.0, t.passive), "Done"),
            "failed" => (glyph(&icons::X, 12.0, t.danger), "Failed"),
            _ => (glyph(&icons::BAN, 12.0, t.passive), "Cancelled"),
        };
        mark.role("img").label(name)
    }

    fn tool(&self, a: &Activity) -> El {
        let t = self.t;
        let mark = match a.activity_kind.as_str() {
            "command" => &icons::SQUARE_TERMINAL,
            "file_change" => &icons::FILE_PEN,
            _ => &icons::WRENCH,
        };
        let output = a.detail.as_ref().and_then(|d| d.text.as_deref()).unwrap_or_default();
        let open = !output.is_empty() && self.app.chat.is_open(self.chat, &a.id);
        let line = if output.is_empty() { row().w_full().gap(8.0).center_y() } else { self.summary(&a.id, &a.summary, open, false) };
        let line = line
            .child(glyph(mark, 14.0, t.muted))
            .child(label(&a.summary, LABEL, t.muted).truncate().grow(1.0).shrink())
            .child(self.status(&a.status));
        let out = col().w_full().child(line);
        if !open {
            return out;
        }
        let end = output.char_indices().nth(OUTPUT_CHARS).map_or(output.len(), |(i, _)| i);
        out.child(
            col().w_full().pl(22.0).pt(6.0).child(
                col()
                    .key("output")
                    .w_full()
                    .max_h(240.0)
                    .radius(RADIUS)
                    .fill(t.card)
                    .scroll(ScrollSpec { stick_bottom: false })
                    .child(label(&output[..end], CAPTION.mono(), t.muted).wrap_anywhere().w_full().padding(10.0).selectable(true))
                    .bar(t),
            ),
        )
    }

    fn plan(&self, a: &Activity) -> El {
        let t = self.t;
        let head = row().gap(8.0).center_y().child(glyph(&icons::LIST_CHECKS, 14.0, t.muted)).child(label("Plan", LABEL, t.muted));
        let steps = a.detail.as_ref().and_then(|d| d.entries.as_deref()).unwrap_or_default().iter().map(|e| {
            let (mark, ink, words) = match e.status.as_str() {
                "completed" => (&icons::CIRCLE_CHECK, t.muted, t.muted),
                "in_progress" => (&icons::CIRCLE_DOT, t.working, t.text),
                _ => (&icons::CIRCLE, t.text, t.text),
            };
            self.note(glyph(mark, 12.0, ink).role("img").label(e.status.replace('_', " ")), &e.content, words).role("listitem")
        });
        col().w_full().gap(6.0).child(head).child(col().role("list").w_full().pl(22.0).gap(4.0).children(steps))
    }

    // ── Requests ──

    /// What an agent asks the user to allow or answer, or what became of it.
    pub fn approval(&self, a: &Activity) -> El {
        match questions_of(a) {
            Some(q) => self.questions(a, q),
            None => self.permission(a),
        }
    }

    fn permission(&self, a: &Activity) -> El {
        let t = self.t;
        let detail = a.detail.as_ref();
        let options = detail.and_then(|d| d.options.as_deref()).unwrap_or_default();
        if a.status != "pending" {
            let decision = detail.and_then(|d| d.decision.as_deref());
            let chosen = options.iter().find(|o| Some(o.id.as_str()) == decision);
            let mark = if chosen.is_some_and(|o| o.kind.starts_with("allow")) { &icons::SHIELD_CHECK } else { &icons::SHIELD_X };
            let verb = match chosen {
                _ if a.status != "resolved" => "No decision (the turn ended)",
                Some(o) => &o.name,
                None => "Decided",
            };
            let words = label(format!("{verb}: {}", a.summary), LABEL, t.muted).truncate().grow(1.0).shrink();
            return row().w_full().gap(8.0).center_y().child(glyph(mark, 14.0, t.muted)).child(words);
        }

        let request = Request::new(self.chat, a);
        let deciding = self.app.chat.deciding.get(&request.key()).cloned().unwrap_or_default();
        let lead = format!("{} asks to: ", self.agent);
        let bold = rune::Span::new(lead.len(), lead.len() + a.summary.len()).weight(500.0);
        let ask = row()
            .w_full()
            .gap(8.0)
            .items_start()
            .child(row().w(14.0).justify_center().child(label("?", weight(BODY, 600.0), t.in_review)))
            .child(label(format!("{lead}{}", a.summary), BODY, t.text).spans(vec![bold]).wrap_anywhere().grow(1.0).shrink().selectable(true));
        let mut card = col().role("group").label("Permission request").w_full().gap(10.0).padding(12.0).radius(RADIUS_LG).fill(t.card).child(ask);
        if let Some(preview) = detail.and_then(|d| d.preview.as_deref()).filter(|p| !p.is_empty()) {
            card = card.child(
                el().w_full().pl(22.0).child(
                    col()
                        .key("preview")
                        .role("region")
                        .label("Details of the request")
                        .focusable(true)
                        .w_full()
                        .max_h(240.0)
                        .radius(RADIUS)
                        .fill(t.active)
                        .scroll(ScrollSpec { stick_bottom: false })
                        .child(label(preview, CONTROL, t.text).wrap_anywhere().w_full().px(12.0).py(8.0).selectable(true))
                        .bar(t),
                ),
            );
        }
        let buttons = options.iter().enumerate().map(|(i, o)| {
            let (request, option) = (request.clone(), o.id.clone());
            let main = i == 0 && o.kind.starts_with("allow");
            let name = if deciding.option.as_deref() == Some(&o.id) { "…" } else { &o.name };
            ui::button(name, if main { Variant::Primary } else { Variant::Secondary })
                .size(Size::Sm)
                .disabled(deciding.option.is_some())
                .on_press(move |app: &mut App| super::decide(app, &request, &option, None))
                .build(t)
                .key(format!("option-{}", o.id))
        });
        card = card.child(row().w_full().flex_wrap().gap(8.0).pl(22.0).children(buttons));
        match &deciding.error {
            Some(e) => card.child(ui::error_text(t, e).pl(22.0)),
            None => card,
        }
    }

    // ── What follows the messages ──

    pub fn working(&self, what: &str) -> El {
        row().role("status").gap(8.0).center_y().child(spinner(self.t, 14.0, self.t.working)).child(label(what, LABEL, self.t.muted))
    }

    /// Messages sent while the agent works. It reads them only when their turn starts, so they do not
    /// steer the running one.
    pub fn queued(&self, messages: &[&Message], behind_turn: bool) -> El {
        let t = self.t;
        let one = messages.len() == 1;
        let note = if behind_turn {
            format!("{} reads {} after the current turn", self.agent, if one { "this" } else { "these" })
        } else {
            format!("Waiting for {}", self.agent)
        };
        let count = if one { "Queued".to_owned() } else { format!("{} queued", messages.len()) };
        let bubbles = messages.iter().map(|m| {
            bubble().key(m.id.clone()).border(1.0, t.border).border_dash(4.0, 3.0).child(label(&m.text, BODY, t.muted).wrap_anywhere().selectable(true))
        });
        col()
            .role("status")
            .label("Queued messages")
            .w_full()
            .gap(6.0)
            .items_end()
            .children(bubbles)
            .child(row().gap(6.0).center_y().child(glyph(&icons::CLOCK, 12.0, t.muted)).child(label(format!("{count} · {note}"), CAPTION, t.muted)))
    }
}

fn bubble() -> El {
    col().max_w_frac(0.85).radius(RADIUS_LG).px(12.0).py(8.0)
}

/// A message in the flow of a page, with what can be done about it under it (`Banner`).
pub(super) fn banner(t: &Theme, error: bool, title: &str, dismiss: Option<El>, body: Option<El>) -> El {
    let ink = if error { t.danger } else { t.muted };
    let head = row()
        .w_full()
        .gap(8.0)
        .items_start()
        .child(row().h(23.0).center_y().child(glyph(&icons::CIRCLE_ALERT, 16.0, ink)))
        .child(label(title, BODY, t.text).wrap_anywhere().grow(1.0).shrink().selectable(true))
        .children(dismiss);
    col().role(if error { "alert" } else { "status" }).w_full().gap(6.0).radius(RADIUS).fill(t.card).px(12.0).py(10.0).child(head).children(body)
}
