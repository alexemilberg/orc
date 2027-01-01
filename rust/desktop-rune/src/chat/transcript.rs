//! A chat's rows in a scrolling column that follows new ones while the reader is at the end. Only the
//! rows near the screen are built, and a row is built again only when what it shows changed.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use rune::{Beat, El, ScrollSpec, Sequence, Tx, col, el, memo};

use super::Flash;
use super::rows::{Look, Rows, banner};
use super::sub_agents::SubAgent;
use super::timeline::{self, Entry, What};
use crate::app::App;
use crate::theme::{CAPTION, Theme};
use crate::ui::{Ui, label};
use crate::wire::Conversation;
use crate::ui::Scrolls as _;

/// The text column of a chat, the composer's too.
pub const COLUMN: f32 = 720.0;
const FLASH_MS: u64 = 1200;

/// A jump's mark, fading out.
pub fn fade() -> Sequence {
    const FADE: &[Beat] = &[Beat::new(0.0).opacity(1.0), Beat::new(FLASH_MS as f64 / 1000.0).opacity(0.0)];
    Sequence::new(FADE)
}

/// A conversation as rows, kept until the conversation is read again.
pub struct Shown {
    /// What was read; the same as `conversation`, except for a sub-agent's.
    source: Rc<Conversation>,
    conversation: Rc<Conversation>,
    entries: Vec<Entry>,
    /// Changes when what an entry shows does, one for each.
    versions: Vec<u64>,
}

impl Shown {
    fn new(source: Rc<Conversation>, conversation: Rc<Conversation>) -> Rc<Self> {
        let entries = timeline::present(&conversation, timeline::build(&conversation));
        let versions = entries.iter().map(|e| version(&conversation, e)).collect();
        Rc::new(Self { source, conversation, entries, versions })
    }
}

fn version(c: &Conversation, entry: &Entry) -> u64 {
    let mut h = DefaultHasher::new();
    for item in entry.items() {
        item.key.hash(&mut h);
        match item.what {
            What::Message(i) => {
                let m = &c.messages[i];
                (m.revision, m.streaming, m.text.len()).hash(&mut h);
            }
            What::Activity(i) => {
                let a = &c.activities[i];
                (a.revision, &a.status, &a.summary).hash(&mut h);
            }
            What::TurnEnd(i) => (&c.turns[i].state, &c.turns[i].error_message).hash(&mut h),
        }
    }
    if let Entry::Files { files, .. } = entry {
        files.iter().for_each(|f| (&f.path, &f.status, f.additions, f.deletions).hash(&mut h));
    }
    h.finish()
}

/// The chat's rows. Called while drawing, so what it works out is kept.
pub fn shown(app: &App, id: &str) -> Option<Rc<Shown>> {
    let conversation = app.data.conversation(id).conversation?;
    let mut all = app.chat.shown.borrow_mut();
    if let Some(s) = all.get(id).filter(|s| Rc::ptr_eq(&s.source, &conversation)) {
        return Some(s.clone());
    }
    let out = Shown::new(conversation.clone(), conversation);
    all.insert(id.to_owned(), out.clone());
    Some(out)
}

/// A sub-agent's rows, kept in the same way.
fn shown_agent(app: &App, chat: &str, source: &Rc<Conversation>, agent: &SubAgent) -> Rc<Shown> {
    let mut all = app.chat.agents.borrow_mut();
    if let Some((_, s)) = all.get(chat).filter(|(id, s)| id == agent.id && Rc::ptr_eq(&s.source, source)) {
        return s.clone();
    }
    let out = Shown::new(source.clone(), agent.conversation().into());
    all.insert(chat.to_owned(), (agent.id.to_owned(), out.clone()));
    out
}

enum Kind {
    /// The agent did not start, or the conversation could not be read.
    ProvisionError(String),
    LoadError(String),
    /// A message, a step, a file list, or the line of a group whose rows follow it.
    Entry(Entry),
    Working(String),
    Queued,
}

/// One row on screen. The rows of an open group are rows of the list too, so a group of hundreds of
/// steps costs no more than the ones in view.
struct Row {
    key: String,
    kind: Kind,
    version: u64,
    /// The groups it is in, outermost first: whether it is the first row of each.
    inside: Vec<bool>,
}

impl Row {
    fn plain(key: &str, kind: Kind) -> Self {
        Self { key: key.into(), kind, version: 0, inside: vec![] }
    }
}

/// Whether a bot's chat leaves the entry out: files have no place there, and the steps of a turn
/// still running are the working line's to tell.
fn hidden(c: &Conversation, entry: &Entry, look: Look) -> bool {
    if look == Look::Chat {
        return false;
    }
    if matches!(entry, Entry::Files { .. }) {
        return true;
    }
    let step = |what| if let What::Activity(i) = what { c.activities.get(i) } else { None };
    look == Look::Bot
        && entry.items().iter().all(|i| {
            step(i.what).is_some_and(|a| a.activity_kind != "approval" && c.turns.iter().any(|t| t.state == "running" && Some(&t.id) == a.turn_id.as_ref()))
        })
}

fn add(app: &App, id: &str, c: &Conversation, entry: Entry, version: u64, inside: Vec<bool>, out: &mut Vec<Row>) {
    let key = entry.key().to_owned();
    let open = app.chat.is_open(id, &key);
    let under = match &entry {
        Entry::Work { items, .. } if open => timeline::group_tool_calls(c, items.clone()),
        Entry::Tools { items, .. } if open => items.iter().cloned().map(Entry::Item).collect(),
        _ => vec![],
    };
    // Below the first row of a group, its nested rows are not that group's first.
    let deeper: Vec<bool> = inside.iter().map(|_| false).collect();
    out.push(Row { key, kind: Kind::Entry(entry), version, inside });
    for (i, e) in under.into_iter().enumerate() {
        let version = self::version(c, &e);
        add(app, id, c, e, version, [deeper.as_slice(), &[i == 0]].concat(), out);
    }
}

fn rows(app: &App, id: &str, look: Look, shown: Option<&Shown>, agent: &str) -> Vec<Row> {
    let mut out = Vec::new();
    let provision = app.data.session(id).and_then(|s| s.provision_error.clone()).filter(|e| !e.is_empty());
    let failed = provision.is_some();
    out.extend(provision.map(|e| Row::plain("provision-error", Kind::ProvisionError(e))));
    out.extend(app.data.conversation(id).error.map(|e| Row::plain("load-error", Kind::LoadError(e))));
    let connecting = |what: String| Row::plain("connecting", Kind::Working(what));
    let Some(s) = shown else {
        if !failed && look == Look::Chat {
            out.push(connecting(format!("Starting {agent}")));
        }
        return out;
    };
    let c = &*s.conversation;
    for (entry, version) in s.entries.iter().zip(&s.versions) {
        if !hidden(c, entry, look) {
            add(app, id, c, entry.clone(), *version, vec![], &mut out);
        }
    }
    if !failed && c.controller == "connecting" {
        out.push(connecting(match look {
            Look::Bot => "Waking up".into(),
            _ => format!("{} {agent}", if c.messages.len() > 1 { "Resuming" } else { "Starting" }),
        }));
    }
    let asks = c.activities.iter().any(|a| a.activity_kind == "approval" && a.status == "pending");
    if is_running(c) && !asks && !c.messages.iter().any(|m| m.streaming) {
        out.push(Row::plain("working", Kind::Working("Working".into())));
    }
    if look != Look::Task && !timeline::queued_messages(c).is_empty() {
        out.push(Row::plain("queued", Kind::Queued));
    }
    out
}

fn is_running(c: &Conversation) -> bool {
    c.turns.iter().any(|t| t.state == "running")
}

pub fn viewport_key(window: &str, id: &str) -> String {
    format!("transcript-{window}-{id}")
}

/// Puts a row inside the hairlines of its groups, with the space over it.
fn place(t: &Theme, row: &Row, first: bool, gap: f32, body: El) -> El {
    let mut out = col().w_full().child(body);
    for (depth, starts) in row.inside.iter().enumerate().rev() {
        let innermost = depth + 1 == row.inside.len();
        let line = col().w_full().child(out).pt(if innermost && !starts { 8.0 } else { 0.0 }).border_sides([0.0, 0.0, 0.0, 1.0], t.border).pl(12.0);
        // A group's line starts below its title.
        out = col().w_full().pl(6.0).pt(if *starts { 8.0 } else { 0.0 }).child(line);
    }
    if row.inside.is_empty() && !first { out.pt(gap) } else { out }
}

pub fn view(app: &App, ui: &Ui, id: &str, look: Look) -> El {
    let shown = shown(app, id);
    let agent = Rows::new(app, ui, id, look).agent;
    let rows = rows(app, id, look, shown.as_deref(), &agent);
    list(app, ui, id, id, look, shown, rows, agent)
}

/// A sub-agent's work in the chat's agent tab, following new rows as the chat does.
pub fn agent_view(app: &App, ui: &Ui, chat: &str, source: &Rc<Conversation>, agent: &SubAgent) -> El {
    let shown = shown_agent(app, chat, source, agent);
    let c = &*shown.conversation;
    let mut rows = Vec::new();
    for (entry, version) in shown.entries.iter().zip(&shown.versions) {
        add(app, chat, c, entry.clone(), *version, vec![], &mut rows);
    }
    if is_running(c) {
        rows.push(Row::plain("working", Kind::Working("Working".into())));
    }
    // The chat under the tab has some of the same rows, and rows are kept by key for the whole window.
    let column = format!("{chat}/{}", agent.id);
    rows.iter_mut().for_each(|r| r.key = format!("{column}/{}", r.key));
    let name = Rows::new(app, ui, chat, Look::Chat).agent;
    list(app, ui, chat, &column, Look::Chat, Some(shown), rows, name)
}

/// `column` names the scrolling column, `id` the chat its rows belong to.
#[allow(clippy::too_many_arguments, reason = "what the two transcripts differ in")]
fn list(app: &App, ui: &Ui, id: &str, column: &str, look: Look, shown: Option<Rc<Shown>>, rows: Vec<Row>, agent: String) -> El {
    let rows: Rc<[Row]> = rows.into();
    let gap = if look == Look::Bot { 6.0 } else { 12.0 };

    let mut keys = DefaultHasher::new();
    rows.iter().for_each(|r| r.key.hash(&mut keys));
    let base = (app.chat.revision, Rc::as_ptr(&ui.t) as usize, agent, app.data.session(id).and_then(|s| s.folder().map(str::to_owned)));

    let key_rows = rows.clone();
    let (t, window, chat, own) = (ui.t.clone(), ui.window.clone(), id.to_owned(), column.to_owned());
    let build = move |app: &App, i: usize| {
        let draw = Rows { column: &own, ..Rows::with(app, &t, &window, &chat, look) };
        let row = &rows[i];
        let put = |body| place(&t, row, i == 0, gap, body);
        match (&row.kind, &shown) {
            (Kind::Entry(e), Some(s)) => memo(row.key.as_str(), (row.version, &row.inside, i == 0, &base), || put(draw.head(&s.conversation, e))),
            (Kind::ProvisionError(e), _) => put(provision_error(&draw, e)),
            (Kind::LoadError(e), _) => put(banner(&t, true, e, None, None)),
            (Kind::Working(what), _) => put(draw.working(what)),
            (Kind::Queued, Some(s)) => put(draw.queued(&timeline::queued_messages(&s.conversation), is_running(&s.conversation))),
            _ => el(),
        }
    };
    let pad = if look == Look::Task { 16.0 } else { 24.0 };
    let list = col()
        .key("rows")
        .role("log")
        .label("Conversation")
        .w_full()
        .max_w(COLUMN)
        .padding(pad)
        .selection_group(true)
        .virtual_rows(key_rows.len(), 40.0, move |_: &App, i| key_rows[i].key.clone().into(), build)
        .virtual_rows_version(keys.finish());
    col()
        .key(viewport_key(&ui.window, column))
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .items_center()
        .scroll(ScrollSpec { stick_bottom: true })
        .child(list)
        .bar(&ui.t)
}

fn provision_error(draw: &Rows, error: &str) -> El {
    let text = col()
        .key("why")
        .w_full()
        .max_h(192.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(label(error, CAPTION.mono(), draw.t.muted).wrap_anywhere().w_full().selectable(true)).bar(draw.t);
    let title = if draw.look == Look::Bot { format!("{} could not start.", draw.agent) } else { "The agent did not start.".into() };
    banner(draw.t, true, &title, None, Some(text))
}

/// Opens what a step is folded into and its own output, brings it to the middle and marks it.
pub fn jump(app: &mut App, id: &str, activity: &str, tx: &mut Tx) {
    let Some(s) = shown(app, id) else { return };
    let has = |e: &&Entry| e.items().iter().any(|i| i.key == activity);
    let Some(entry) = s.entries.iter().find(has) else { return };
    app.chat.set_open(id, entry.key());
    // Folded work groups its tool calls once more.
    if let Entry::Work { items, .. } = entry {
        let groups = timeline::group_tool_calls(&s.conversation, items.clone());
        if let Some(group) = groups.iter().find(has) {
            app.chat.set_open(id, group.key());
        }
    }
    app.chat.set_open(id, activity);

    let turn = app.chat.revision;
    app.chat.flash = Some(Flash { chat: id.to_owned(), activity: activity.to_owned(), turn });
    app.after(FLASH_MS, move |app, _| {
        if app.chat.flash.as_ref().is_some_and(|f| f.turn == turn) {
            app.chat.flash = None;
            app.chat.revision += 1;
        }
    });
    let viewport = viewport_key(tx.window_key().filter(|w| w.starts_with("chat:")).unwrap_or(crate::app::MAIN_WINDOW), id);
    tx.release_stick_bottom(viewport.clone());
    tx.scroll_center_in(viewport, activity);
}
