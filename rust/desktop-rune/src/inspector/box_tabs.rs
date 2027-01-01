//! The tabs on top of a chat's message box: its plan, the files it changed, its pull requests and what runs now. Pressing one opens it over the tabs, so they stay under the pointer.

use std::collections::HashSet;
use std::rc::Rc;

use rune::{Cx, El, ScrollSpec, Tx, col, row};

use crate::app::App;
use crate::chat::{self, sub_agents::is_late_step};
use crate::composer::Over;
use crate::icons;
use crate::sidebar;
use crate::theme::{CAPTION, LABEL, RADIUS_SM, Theme};
use crate::ui::Scrolls as _;
use crate::ui::{Ui, glyph, label, spinner};
use crate::wire::{Activity, Conversation, PlanEntry, SessionView};

use super::model::{self, ChangedFile};
use super::parts::{effect, empty, list_row};
use super::{overview, pulls, time};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BoxTab {
    Plan,
    Files,
    Pulls,
    Running,
}

/// A command gets its tab only once it has run this long: most end sooner, and the tab would blink.
const LASTS_MS: i64 = 3000;
/// How tall an open tab grows, also as a share of the window.
const MAX_HEIGHT: f32 = 260.0;
const MAX_SHARE: f32 = 0.4;

/// A command or an agent at work.
#[derive(Debug, PartialEq)]
struct Running {
    key: String,
    agent: bool,
    name: String,
    /// The step that started it, to go to. None for what a sub-agent does after its turn, which the chat does not show.
    step: Option<String>,
    /// Since when, in epoch milliseconds.
    since: i64,
    /// It goes on when the turn ends.
    background: bool,
}

impl Running {
    /// When it is worth a tab.
    fn shows_at(&self) -> i64 {
        if self.agent || self.background { self.since } else { self.since + LASTS_MS }
    }
}

/// What the tabs say of a conversation, kept until it is read again.
pub struct Facts {
    of: Rc<Conversation>,
    folder: Option<String>,
    plan: Vec<PlanEntry>,
    files: Vec<ChangedFile>,
    running: Vec<Running>,
}

fn facts(app: &App, s: &SessionView) -> Option<Rc<Facts>> {
    let of = app.data.conversation(&s.id).conversation?;
    let mut all = app.inspector.facts.borrow_mut();
    if let Some(known) = all.get(&s.id).filter(|f| Rc::ptr_eq(&f.of, &of) && f.folder.as_deref() == s.folder()) {
        return Some(known.clone());
    }
    let out = Rc::new(Facts {
        folder: s.folder().map(str::to_owned),
        plan: model::latest_plan(&of.activities).unwrap_or_default().to_vec(),
        files: model::changed_files(&of.activities, s.folder()),
        running: running(&of),
        of,
    });
    all.insert(s.id.clone(), out.clone());
    Some(out)
}

fn detail<'a>(a: &'a Activity, key: &str) -> Option<&'a str> {
    a.detail.as_ref()?.other.get(key)?.as_str()
}

/// The commands and agents at work, the longest first. One started in the background is a step that has ended, so the
/// daemon lists those apart; one that waits for the user's permission does not run yet.
fn running(c: &Conversation) -> Vec<Running> {
    let asks = c.activities.iter().filter(|a| a.activity_kind == "approval" && a.status == "pending");
    let waiting: HashSet<&str> = asks.filter_map(|a| detail(a, "toolCallId")).collect();
    let since = |at: &str| time::parse_ms(at).unwrap_or_default();
    let step = |a: &Activity| (!is_late_step(a)).then(|| a.id.clone());
    let steps = c.activities.iter().filter(|a| a.status == "running").filter_map(|a| {
        // An agent at work is kept with the reasoning, where only it is a tool call.
        let call = detail(a, "toolCallId");
        let agent = a.activity_kind == "reasoning" && call.is_some();
        let runs = (agent || a.activity_kind == "command") && !call.is_some_and(|call| waiting.contains(call));
        runs.then(|| Running { key: a.id.clone(), agent, name: a.summary.clone(), step: step(a), since: since(&a.created_at), background: false })
    });
    let behind = c.background.iter().map(|b| Running {
        key: format!("background {}", b.id),
        agent: b.kind == "agent",
        name: b.command.as_ref().unwrap_or(&b.description).clone(),
        step: b.tool_call_id.as_deref().and_then(|call| c.activities.iter().find(|a| a.activity_kind != "approval" && detail(a, "toolCallId") == Some(call))).and_then(step),
        since: since(&b.started_at),
        background: true,
    });
    let mut out: Vec<Running> = steps.chain(behind).collect();
    out.sort_by_key(|r| r.since);
    out
}

/// Whether a chat on screen shows its pull requests over its message box.
pub fn shows_pulls(app: &App, chat: &str) -> bool {
    app.inspector.box_tabs.get(chat) == Some(&BoxTab::Pulls)
}

/// The tabs, and what the open one shows. None when there is nothing to tell.
pub fn view(app: &App, cx: &Cx<App>, ui: &Ui, s: &SessionView) -> Option<Over> {
    if s.is_plain() {
        return None;
    }
    let t = &ui.t;
    let facts = facts(app, s);
    let now = time::now_ms();
    let open = app.inspector.box_tabs.get(&s.id).copied();
    let (plan, files, all) = facts.as_deref().map_or((&[][..], &[][..], &[][..]), |f| (&f.plan, &f.files, &f.running));
    let (running, soon): (Vec<&Running>, Vec<&Running>) = all.iter().partition(|r| r.shows_at() <= now);
    if let Some(at) = soon.iter().map(|r| r.shows_at()).min() {
        cx.wake_at_unix(at);
    }

    let mut tabs = Vec::new();
    let mut add = |which, mark: El, name: &str, note: String, help: String| tabs.push(tab(t, &s.id, which, open == Some(which), mark, name, &note, help));
    let icon = |i| glyph(i, 12.0, t.muted);
    if !plan.is_empty() {
        let done = plan.iter().filter(|e| e.status == "completed").count();
        add(BoxTab::Plan, icon(&icons::LIST_CHECKS), "Plan", format!("{done}/{}", plan.len()), format!("Plan: {done} of {} steps done", plan.len()));
    }
    if !files.is_empty() {
        add(BoxTab::Files, icon(&icons::FILE_DIFF), "Files", files.len().to_string(), format!("Files changed: {}", files.len()));
    }
    let prs = s.prs.as_deref().unwrap_or_default();
    if let Some(mark) = sidebar::pull_icon(ui, s, None) {
        let help: Vec<String> = prs.iter().map(sidebar::pull_line).collect();
        let (name, note) = if let [pr] = prs { ("PR", format!("#{}", pr.number)) } else { ("PRs", prs.len().to_string()) };
        add(BoxTab::Pulls, mark, name, note, help.join("\n"));
    }
    // Last, as it comes and goes: the others stay where they are. An open one stays too, rather than close by itself.
    if !running.is_empty() || open == Some(BoxTab::Running) {
        let mark = if running.is_empty() { icon(&icons::SQUARE_TERMINAL) } else { spinner(t, 12.0, t.working) };
        add(BoxTab::Running, mark, "Running", running.len().to_string(), running_help(&running));
    }
    if tabs.is_empty() {
        return None;
    }

    let body = match open {
        Some(BoxTab::Plan) if !plan.is_empty() => Some(vec![col().w_full().px(12.0).py(4.0).child(overview::plan_list(t, plan))]),
        Some(BoxTab::Files) if !files.is_empty() => Some(files.iter().map(|f| overview::file_row(t, &s.id, f)).collect()),
        Some(BoxTab::Pulls) if !prs.is_empty() => {
            let (id, work) = (s.id.clone(), app.inspector.work_key(&s.id, facts.as_ref().map(|f| &*f.of)));
            let read = effect(format!("pulls {id} {work}"), move |app, _| pulls::shown(app, &id));
            Some(vec![read, col().w_full().px(12.0).children(pulls::list(app, t, &s.id))])
        }
        Some(BoxTab::Running) if running.is_empty() => Some(vec![row().px(12.0).h(28.0).center_y().child(empty(t, "Nothing is running now."))]),
        Some(BoxTab::Running) => {
            cx.wake_at_unix(now + 1000);
            Some(running.iter().map(|r| running_row(t, &s.id, r, now)).collect())
        }
        _ => None,
    };
    let panel = body.map(|body| {
        col()
            .key(format!("box-tab-{}-{}", s.id, open.map_or(0, |o| o as u8)))
            .role("region")
            .label(open.map_or("", name_of))
            .w_full()
            .max_h(MAX_HEIGHT.min(ui.size.1 * MAX_SHARE))
            .scroll(ScrollSpec { stick_bottom: false })
            .child(col().w_full().py(6.0).children(body))
            .bar(t)
    });
    Some(Over { panel, tabs: strip(tabs) })
}

fn strip(tabs: Vec<El>) -> El {
    // In a row of their own: Rune widens the only child of what scrolls sideways to fill it, which would be a lone tab.
    let tabs = row().gap(2.0).children(tabs);
    row().key("box-tabs").role("group").label("Chat details").w_full().px(10.0).scroll_x().scroll_x_wheel(true).child(tabs)
}

fn name_of(tab: BoxTab) -> &'static str {
    match tab {
        BoxTab::Plan => "Plan",
        BoxTab::Files => "Files changed",
        BoxTab::Pulls => "Pull requests",
        BoxTab::Running => "Running",
    }
}

#[allow(clippy::too_many_arguments, reason = "one call, for each tab")]
fn tab(t: &Theme, chat: &str, which: BoxTab, on: bool, mark: El, name: &str, note: &str, help: String) -> El {
    let id = chat.to_owned();
    row()
        .key(format!("box-tab {}", which as u8))
        .role("button")
        .label(help.clone())
        .help(help)
        .expanded(on)
        .focusable(true)
        .hover_group()
        .h(26.0)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .corners([RADIUS_SM, RADIUS_SM, 0.0, 0.0])
        .fill(if on { t.card } else { t.card.alpha(t.card.a * 0.5) })
        .hover(t.card)
        .on_press(move |app: &mut App| {
            if app.inspector.box_tabs.get(&id) == Some(&which) {
                app.inspector.box_tabs.remove(&id);
            } else {
                app.inspector.box_tabs.insert(id.clone(), which);
            }
        })
        .child(mark)
        .child(label(name, CAPTION, if on { t.text } else { t.muted }).group_color(t.text).nowrap())
        .child(label(note, CAPTION.mono(), t.muted).nowrap())
}

/// "Running: 1 agent, 2 commands".
fn running_help(running: &[&Running]) -> String {
    let agents = running.iter().filter(|r| r.agent).count();
    let count = |n: usize, what: &str| (n > 0).then(|| format!("{n} {what}{}", if n == 1 { "" } else { "s" }));
    let parts: Vec<String> = [count(agents, "agent"), count(running.len() - agents, "command")].into_iter().flatten().collect();
    if parts.is_empty() { "Nothing is running now".into() } else { format!("Running: {}", parts.join(", ")) }
}

fn running_row(t: &Theme, chat: &str, r: &Running, now: i64) -> El {
    let (mark, font) = if r.agent { (&icons::BOT, LABEL) } else { (&icons::SQUARE_TERMINAL, CAPTION.mono()) };
    let what = if r.agent { "Agent" } else { "Command" };
    let help = format!("{what}{}: {}", if r.background { " in the background" } else { "" }, r.name);
    let line = match &r.step {
        Some(_) => list_row(t, r.key.clone(), &help),
        None => row().key(r.key.clone()).label(help.clone()).w_full().h(28.0).px(18.0).gap(8.0).center_y(),
    };
    let line = line
        .help(help)
        .child(glyph(mark, 14.0, t.muted))
        .child(label(r.name.clone(), font, t.text).truncate().grow(1.0).shrink())
        .children(r.background.then(|| label("Background", CAPTION, t.muted).nowrap()))
        .child(label(time::duration(now - r.since), CAPTION.mono(), t.passive).nowrap());
    let (id, Some(step)) = (chat.to_owned(), r.step.clone()) else { return line };
    line.on_press(move |app: &mut App, tx: &mut Tx| chat::jump_to(app, &id, &step, tx))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn talk(activities: Value, background: Value) -> Conversation {
        serde_json::from_value(json!({ "controller": "busy", "activities": activities, "background": background })).unwrap()
    }

    fn act(id: &str, kind: &str, status: &str, second: u32, detail: Value) -> Value {
        json!({"id": id, "activityKind": kind, "status": status, "summary": id, "createdAt": format!("1970-01-01T00:00:{second:02}Z"), "detail": detail})
    }

    #[test]
    fn what_runs_is_commands_and_agents_but_not_what_waits_for_a_yes() {
        let c = talk(
            json!([
                act("ended", "command", "completed", 1, json!({"toolCallId": "t1"})),
                act("serve", "command", "completed", 2, json!({"toolCallId": "t2"})),
                act("thinking", "reasoning", "running", 3, json!({"text": "hmm"})),
                act("review", "reasoning", "running", 9, json!({"toolCallId": "t3", "toolKind": "think"})),
                act("cargo test", "command", "running", 4, json!({"toolCallId": "t4"})),
                act("rm", "command", "running", 5, json!({"toolCallId": "t5"})),
                act("asks", "approval", "pending", 5, json!({"toolCallId": "t5"})),
                act("edit", "file_change", "running", 6, json!({"toolCallId": "t6"})),
            ]),
            json!([{"id": "b1", "kind": "shell", "description": "Serve", "command": "npm run dev", "toolCallId": "t2", "startedAt": "1970-01-01T00:00:02Z"}]),
        );
        let all = running(&c);
        let rows: Vec<_> = all.iter().map(|r| (r.name.as_str(), r.step.as_deref(), r.agent, r.background)).collect();
        assert_eq!(rows, [("npm run dev", Some("serve"), false, true), ("cargo test", Some("cargo test"), false, false), ("review", Some("review"), true, false)]);
        assert_eq!(all.iter().map(Running::shows_at).collect::<Vec<_>>(), [2000, 4000 + LASTS_MS, 9000], "only a command waits to be shown");
        assert_eq!(running_help(&all.iter().collect::<Vec<_>>()), "Running: 1 agent, 2 commands");
    }

    #[test]
    fn what_a_sub_agent_runs_after_its_turn_has_no_step_to_go_to() {
        let c = talk(json!([act("ls", "command", "running", 1, json!({"toolCallId": "s1", "parentToolCallId": "t1"}))]), json!([]));
        assert_eq!(running(&c).iter().map(|r| (r.name.as_str(), r.step.as_deref())).collect::<Vec<_>>(), [("ls", None)]);
    }

    #[test]
    fn a_tab_is_as_wide_as_what_it_says_also_when_alone() {
        let place = |count: usize| {
            let view = |count: &usize, _: &mut Cx<usize>| {
                let tabs = (0..*count).map(|i| row().key(format!("tab {i}")).h(26.0).px(10.0).child(rune::el().size(40.0, 12.0)));
                col().w_full().child(strip(tabs.collect()))
            };
            let mut rt = rune::Runtime::new(count, view, (700.0, 400.0), rune::Env::new(true, 1.0));
            rt.frame(0.0);
            let last = format!("tab {}", count - 1);
            let [x, _, w, _] = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(last.as_str())).unwrap().rect;
            (x, w)
        };
        assert_eq!((place(1), place(2)), ((10.0, 60.0), (72.0, 60.0)));
        assert_eq!(place(20), (10.0 + 19.0 * 62.0, 60.0), "too many scroll, and are not squeezed");
    }

    #[test]
    fn a_server_that_says_nothing_of_the_background_still_reads() {
        let c: Conversation = serde_json::from_value(json!({ "controller": "ready" })).unwrap();
        assert!(running(&c).is_empty());
    }
}
