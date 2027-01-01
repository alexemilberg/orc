//! A chat's pull requests on its row (`lib/pull-requests.ts`, `PullIcon.tsx`), and keeping them current (`lib/pull-refresh.ts`).

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use rune::{Color, El, Tx, row};

use super::chats;
use crate::app::{App, Mode};
use crate::inspector;
use crate::theme::Theme;
use crate::ui::Ui;
use crate::wire::{SessionPull, SessionView, daemon_of};

/// What a fact asks for, the most pressing first.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Tone {
    Bad,
    Caution,
    Running,
    Good,
    Merged,
    Neutral,
}

impl Tone {
    fn color(self, t: &Theme) -> Color {
        match self {
            Self::Bad => t.danger,
            Self::Caution => t.in_review,
            Self::Running => t.working,
            Self::Good => t.ready,
            Self::Merged => t.merged,
            Self::Neutral => t.muted,
        }
    }
}

fn facts(pr: &SessionPull) -> Vec<(&'static str, Tone)> {
    match pr.state.as_str() {
        "merged" => return vec![("Merged", Tone::Merged)],
        "closed" => return vec![("Closed", Tone::Neutral)],
        _ => {}
    }
    let mut out = vec![(if pr.state == "draft" { "Draft" } else { "Open" }, Tone::Neutral)];
    if pr.mergeability == "conflicting" {
        out.push(("Conflicts", Tone::Bad));
    }
    match pr.ci.as_str() {
        "failing" => out.push(("Checks failed", Tone::Bad)),
        "pending" => out.push(("Checks running", Tone::Running)),
        "passing" => out.push(("Checks passed", Tone::Good)),
        _ => {}
    }
    match pr.review.as_str() {
        "changes_requested" => out.push(("Changes requested", Tone::Bad)),
        "review_required" => out.push(("Needs review", Tone::Caution)),
        "approved" => out.push(("Approved", Tone::Good)),
        _ => {}
    }
    out
}

/// The fact that most needs someone. A draft stays quiet unless something is wrong.
fn tone(pr: &SessionPull) -> Tone {
    let has = |tone| facts(pr).iter().any(|f| f.1 == tone);
    if has(Tone::Merged) {
        Tone::Merged
    } else if has(Tone::Bad) {
        Tone::Bad
    } else if pr.state != "open" {
        Tone::Neutral
    } else {
        [Tone::Running, Tone::Caution].into_iter().find(|t| has(*t)).unwrap_or(Tone::Good)
    }
}

/// The one a chat's single icon stands for: an open one before a finished one, then the most pressing, then the newest.
fn leading(prs: &[SessionPull]) -> Option<&SessionPull> {
    let state = |pr: &SessionPull| ["open", "draft", "merged", "closed"].iter().position(|s| *s == pr.state);
    prs.iter().rev().min_by_key(|pr| (state(pr), tone(pr) as u8))
}

/// `PR #12: Open, Checks failed`.
pub fn line(pr: &SessionPull) -> String {
    let labels: Vec<&str> = facts(pr).iter().map(|f| f.0).collect();
    format!("PR #{}: {}", pr.number, labels.join(", "))
}

/// The row's icon: its shape is the state, its colour what most needs someone. `ink` recolours it on a tinted row.
pub fn icon(ui: &Ui, s: &SessionView, ink: Option<Color>) -> Option<El> {
    let prs = s.prs.as_deref()?;
    let pr = leading(prs)?;
    let lines: Vec<String> = prs.iter().map(line).collect();
    let mark = inspector::pull_icon(ui, &pr.state, 12.0).color(ink.unwrap_or_else(|| tone(pr).color(&ui.t)));
    Some(row().role("img").label(lines.join("; ")).help(lines.join("\n")).child(mark))
}

struct Asked {
    at: Instant,
    status: String,
    /// The agent has stopped since.
    stopped: bool,
}

/// The daemon asks a code host only when a client wants it to, so while the sidebar shows, its chats
/// are asked about in turn; while it is hidden, only the chat on the page, whose message box tells of them.
/// What changed arrives as a session event.
#[derive(Default)]
pub struct Refresh {
    asked: HashMap<String, Asked>,
    running: HashSet<String>,
}

impl Refresh {
    fn note_stopped(&mut self, sessions: &[SessionView]) {
        for s in sessions {
            if let Some(last) = self.asked.get_mut(&s.id) {
                last.stopped |= last.status == "working" && s.status != "working";
                last.status.clone_from(&s.status);
            }
        }
    }

    /// One never asked about, else the one asked longest ago among those due.
    fn next<'a>(&self, sessions: impl Iterator<Item = &'a SessionView>, now: Instant) -> Option<&'a SessionView> {
        let due = sessions.filter(|s| self.asked.get(&s.id).is_none_or(|last| now - last.at >= gap(s, last)));
        due.min_by_key(|s| self.asked.get(&s.id).map(|last| last.at))
    }
}

/// The likelier a change is, the sooner: the agent may just have opened one; an open one's checks and review happen elsewhere.
fn gap(s: &SessionView, last: &Asked) -> Duration {
    let open = || s.prs.iter().flatten().any(|pr| pr.state == "open" || pr.state == "draft");
    Duration::from_secs(match () {
        _ if last.stopped => 15,
        _ if s.status == "working" => 60,
        _ if open() => 120,
        _ => 600,
    })
}

/// Asks about what is due, one chat at a time on each daemon, so a long list is no burst.
pub fn refresh(app: &mut App) {
    app.sidebar.pulls.note_stopped(&app.data.sessions);
    if !(app.sidebar.visible && app.mode == Mode::Code) {
        return;
    }
    let all = super::on_screen(app);
    let ready: Vec<String> = app.data.daemons().iter().filter(|d| d.state.is_ready()).map(|d| d.id.clone()).collect();
    for daemon in ready {
        if app.sidebar.pulls.running.contains(&daemon) {
            continue;
        }
        let selected = app.page_chat();
        let mine = app.data.sessions.iter().filter(|s| daemon_of(&s.id) == daemon && !s.is_plain() && if all { chats::listed(s, selected) } else { selected == Some(s.id.as_str()) });
        let Some((id, status)) = app.sidebar.pulls.next(mine, Instant::now()).map(|s| (s.id.clone(), s.status.clone())) else { continue };
        // Noted first: one that fails waits its turn like the others.
        app.sidebar.pulls.asked.insert(id.clone(), Asked { at: Instant::now(), status, stopped: false });
        app.sidebar.pulls.running.insert(daemon.clone());
        app.spawn(
            move |api| api.session(&id, "GET", "/pr?refresh=true", None).map(drop),
            move |app, _, _: &mut Tx| {
                app.sidebar.pulls.running.remove(&daemon);
                refresh(app);
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(number: i64, state: &str, ci: &str, review: &str) -> SessionPull {
        SessionPull { number, state: state.into(), ci: ci.into(), review: review.into(), ..Default::default() }
    }

    #[test]
    fn a_pull_requests_line_and_tone() {
        assert_eq!(line(&pr(12, "open", "failing", "approved")), "PR #12: Open, Checks failed, Approved");
        assert_eq!(tone(&pr(1, "open", "failing", "approved")), Tone::Bad);
        assert_eq!(tone(&pr(1, "open", "pending", "review_required")), Tone::Running);
        assert_eq!(tone(&pr(1, "open", "", "")), Tone::Good);
        assert_eq!(tone(&pr(1, "draft", "pending", "")), Tone::Neutral);
        assert_eq!(tone(&pr(1, "merged", "failing", "")), Tone::Merged);
    }

    #[test]
    fn the_icon_stands_for_the_most_pressing_open_one() {
        let of = |prs: &[SessionPull]| leading(prs).map(|p| p.number);
        assert_eq!(of(&[pr(1, "merged", "", ""), pr(2, "open", "", ""), pr(3, "open", "failing", "")]), Some(3));
        assert_eq!(of(&[pr(1, "open", "", ""), pr(2, "open", "", "")]), Some(2), "the newest of equals");
        assert_eq!(of(&[]), None);
    }

    #[test]
    fn asks_about_a_new_chat_first_then_the_longest_waiting_due_one() {
        let chat = |id: &str, status: &str| SessionView { id: id.into(), status: status.into(), ..Default::default() };
        let t0 = Instant::now();
        let mut r = Refresh::default();
        let mut list = [chat("a", "working"), chat("b", "idle")];
        let next = |r: &Refresh, list: &[SessionView], secs| r.next(list.iter(), t0 + Duration::from_secs(secs)).map(|s| s.id.clone());
        r.asked.insert("a".into(), Asked { at: t0, status: "working".into(), stopped: false });
        assert_eq!(next(&r, &list, 0).as_deref(), Some("b"));
        r.asked.insert("b".into(), Asked { at: t0, status: "idle".into(), stopped: false });
        assert_eq!(next(&r, &list, 59), None);
        assert_eq!(next(&r, &list, 60).as_deref(), Some("a"));
        list[0].status = "idle".into();
        r.note_stopped(&list);
        assert_eq!(next(&r, &list, 15).as_deref(), Some("a"), "its agent just stopped");
    }
}
