//! Which chats a list shows, in what order and colour (`lib/ended-chats.ts`, `recent-chats.ts`, `session-tint.ts`, `unseen-chats.ts`).

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::app::Mode;
use crate::theme::{Theme, Tint};
use crate::wire::{SessionView, daemon_of};

/// Milliseconds since 1970 of an RFC 3339 time.
pub fn time_ms(s: &str) -> Option<i64> {
    let num = |from: usize, to: usize| s.get(from..to)?.parse::<i64>().ok();
    let b = s.as_bytes();
    if b.get(4) != Some(&b'-') || b.get(7) != Some(&b'-') || b.get(13) != Some(&b':') || b.get(16) != Some(&b':') {
        return None;
    }
    let (year, month, day) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let seconds = num(11, 13)? * 3600 + num(14, 16)? * 60 + num(17, 19)?;
    let rest = &s[19..];
    let digits = rest.strip_prefix('.').map_or("", |r| &r[..r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len())]);
    let ms = format!("{digits:0<3}").get(..3)?.parse::<i64>().ok()?;
    let zone = &rest[if digits.is_empty() { 0 } else { digits.len() + 1 }..];
    let offset = match zone {
        "Z" | "z" => 0,
        _ => {
            let (h, m) = zone.get(1..)?.split_once(':')?;
            let minutes = h.parse::<i64>().ok()? * 60 + m.parse::<i64>().ok()?;
            if zone.starts_with('-') { -minutes } else { minutes }
        }
    };
    // Days from 1970 to a date of the Gregorian calendar, counting years from March.
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + day - 1 - 719_468;
    Some((days * 86_400 + seconds - offset * 60) * 1000 + ms)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// The chats a mode lists. Bots list themselves.
pub fn in_mode(mode: Mode, s: &SessionView) -> bool {
    match mode {
        Mode::Code => !s.is_plain(),
        Mode::Chat => s.is_plain(),
        Mode::Bots => false,
    }
}

/// Settled and out of the sidebar: archived or marked done, and the agent is not working or asking.
pub fn is_done(s: &SessionView) -> bool {
    s.status == "done"
}

/// Marked done (its end is scheduled) or already ended.
pub fn is_finished(s: &SessionView) -> bool {
    s.is_terminated || is_set(&s.ends_at)
}

pub fn is_set(s: &Option<String>) -> bool {
    s.as_ref().is_some_and(|s| !s.is_empty())
}

/// Ended, done and archived chats are hidden, except the one on screen, so finishing a chat
/// does not pull its row out from under the pointer.
pub fn listed(s: &SessionView, selected: Option<&str>) -> bool {
    (!s.is_terminated && !is_done(s)) || Some(s.id.as_str()) == selected
}

/// When a chat marked done ends, from `now`: "in 11 h 40 min", "in 5 min", or "within a minute" once due.
pub fn ends_label(ends_at: &str, now: i64) -> String {
    let minutes = time_ms(ends_at).map_or(0, |at| (at - now + 59_999).div_euclid(60_000));
    let (h, m) = (minutes / 60, minutes % 60);
    match (h, m) {
        _ if minutes <= 1 => "within a minute".into(),
        (0, m) => format!("in {m} min"),
        (h, 0) => format!("in {h} h"),
        (h, m) => format!("in {h} h {m} min"),
    }
}

/// When the chat last did something.
pub fn activity_time(s: &SessionView) -> i64 {
    [&s.activity.last_activity_at, &s.updated_at, &s.created_at].into_iter().find_map(|t| time_ms(t)).unwrap_or(0)
}

/// The listed chats of every project, the newest first. `sessions` holds one daemon's chats after another's,
/// each in its daemon's order, which is kept; several daemons are interleaved by when each chat last did something.
pub fn recent<'a>(sessions: impl IntoIterator<Item = &'a SessionView>, selected: Option<&str>) -> Vec<&'a SessionView> {
    let mut lists: Vec<Vec<&SessionView>> = Vec::new();
    for s in sessions.into_iter().filter(|s| listed(s, selected)) {
        match lists.iter_mut().find(|l| daemon_of(&l[0].id) == daemon_of(&s.id)) {
            Some(l) => l.push(s),
            None => lists.push(vec![s]),
        }
    }
    if lists.len() < 2 {
        return lists.pop().unwrap_or_default();
    }
    let mut heads = vec![0; lists.len()];
    let mut merged = Vec::new();
    // Of two equally recent heads, the first daemon's goes first.
    while let Some(i) = (0..lists.len()).filter(|&i| heads[i] < lists[i].len()).rev().max_by_key(|&i| activity_time(lists[i][heads[i]])) {
        merged.push(lists[i][heads[i]]);
        heads[i] += 1;
    }
    merged
}

/// What a flat-list card's right edge says. Unlike the row's fill it also marks a failure already seen, and settled chats.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stripe {
    Working,
    Asking,
    Ready,
    Failed,
    Settled,
}

pub fn stripe(s: &SessionView, unseen: bool) -> Option<Stripe> {
    match s.status.as_str() {
        "working" => Some(Stripe::Working),
        "needs_input" => Some(Stripe::Asking),
        _ if s.is_terminated || is_done(s) => Some(Stripe::Settled),
        "exited" => Some(Stripe::Failed),
        _ if is_set(&s.last_turn_error) => Some(Stripe::Failed),
        _ => unseen.then_some(Stripe::Ready),
    }
}

/// A colour for the row of a chat that is not open, when there is something to notice. None for a quiet chat.
pub fn tint(t: &Theme, s: &SessionView, unseen: bool) -> Option<Tint> {
    match s.status.as_str() {
        "working" => Some(t.tint_working),
        "needs_input" => Some(t.tint_asking),
        _ if !unseen => None,
        "exited" => Some(t.tint_failed),
        _ if is_set(&s.last_turn_error) => Some(t.tint_failed),
        _ => Some(t.tint_ready),
    }
}

/// The chats whose turn ended while no window showed them. A chat joins when it leaves `working` off screen,
/// and leaves once it is on screen or works again.
pub fn next_unseen(unseen: &BTreeSet<String>, before: &HashMap<String, String>, sessions: &[SessionView], on_screen: &HashSet<String>) -> BTreeSet<String> {
    let live: HashSet<&str> = sessions.iter().map(|s| s.id.as_str()).collect();
    // A daemon with no chats in the list is down or still loading: its marks stay.
    let daemons: HashSet<&str> = sessions.iter().map(|s| daemon_of(&s.id)).collect();
    let mut next: BTreeSet<String> = unseen.iter().filter(|id| live.contains(id.as_str()) || !daemons.contains(daemon_of(id))).cloned().collect();
    for s in sessions {
        if s.status == "working" {
            next.remove(&s.id);
        } else if before.get(&s.id).is_some_and(|b| b == "working") {
            next.insert(s.id.clone());
        }
    }
    next.retain(|id| !on_screen.contains(id));
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(id: &str, at: &str, status: &str) -> SessionView {
        let mut s = SessionView { id: id.into(), status: status.into(), is_terminated: status == "terminated", ..Default::default() };
        s.activity.last_activity_at = at.into();
        s
    }

    fn ids(list: Vec<&SessionView>) -> Vec<&str> {
        list.into_iter().map(|s| s.id.as_str()).collect()
    }

    #[test]
    fn reads_times() {
        assert_eq!(time_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(time_ms("2026-12-08T13:24:00.5Z"), Some(1_796_736_240_500));
        assert_eq!(time_ms("2026-12-08T15:24:00+02:00"), time_ms("2026-12-08T13:24:00.000000Z"));
        assert_eq!(time_ms("garbage"), None);
        assert_eq!(time_ms(""), None);
    }

    #[test]
    fn hides_ended_and_done_chats_but_for_the_one_on_screen() {
        let all = [chat("a", "", "idle"), chat("b", "", "terminated"), chat("c", "", "done")];
        assert_eq!(ids(recent(&all, None)), ["a"]);
        assert_eq!(ids(recent(&all, Some("c"))), ["a", "c"]);
    }

    #[test]
    fn keeps_each_daemons_order_and_interleaves_several() {
        let one = [chat("a", "2026-12-01T00:00:00Z", "idle"), chat("b", "2026-12-05T00:00:00Z", "idle")];
        assert_eq!(ids(recent(&one, None)), ["a", "b"]);
        let two = [
            chat("local:l1", "2026-12-10T00:00:00Z", "idle"),
            chat("local:l2", "2026-12-02T00:00:00Z", "idle"),
            chat("srv:r1", "2026-12-12T00:00:00Z", "idle"),
            chat("srv:r2", "2026-12-05T00:00:00Z", "idle"),
        ];
        assert_eq!(ids(recent(&two, None)), ["srv:r1", "local:l1", "srv:r2", "local:l2"]);
    }

    #[test]
    fn the_stripe_marks_what_needs_noticing() {
        let s = |status: &str| chat("a", "", status);
        assert_eq!(stripe(&s("working"), false), Some(Stripe::Working));
        assert_eq!(stripe(&s("needs_input"), false), Some(Stripe::Asking));
        assert_eq!(stripe(&s("idle"), true), Some(Stripe::Ready));
        assert_eq!(stripe(&s("idle"), false), None);
        assert_eq!(stripe(&SessionView { last_turn_error: Some("boom".into()), ..s("idle") }, false), Some(Stripe::Failed));
        assert_eq!(stripe(&s("exited"), false), Some(Stripe::Failed));
        assert_eq!(stripe(&s("done"), false), Some(Stripe::Settled));
        assert_eq!(stripe(&s("terminated"), true), Some(Stripe::Settled));
    }

    #[test]
    fn says_how_long_until_a_done_chat_ends() {
        let now = time_ms("2026-12-19T10:00:00Z").unwrap();
        assert_eq!(ends_label("2026-12-19T22:00:00Z", now), "in 12 h");
        assert_eq!(ends_label("2026-12-19T21:40:00Z", now), "in 11 h 40 min");
        assert_eq!(ends_label("2026-12-19T10:05:00Z", now), "in 5 min");
        assert_eq!(ends_label("2026-12-19T09:00:00Z", now), "within a minute");
        assert_eq!(ends_label("garbage", now), "within a minute");
    }

    /// `unseen`, each chat's last and present status, and what is on screen.
    fn unseen(marks: &[&str], chats: &[(&str, &str, &str)], shown: &[&str]) -> Vec<String> {
        let before = chats.iter().map(|(id, was, _)| (id.to_string(), was.to_string())).collect();
        let sessions: Vec<_> = chats.iter().map(|(id, _, now)| chat(id, "", now)).collect();
        next_unseen(&marks.iter().map(|s| s.to_string()).collect(), &before, &sessions, &shown.iter().map(|s| s.to_string()).collect()).into_iter().collect()
    }

    #[test]
    fn a_chat_is_unseen_when_its_turn_ends_off_screen() {
        assert_eq!(unseen(&[], &[("a", "working", "idle"), ("b", "working", "idle")], &["b"]), ["a"]);
        assert!(unseen(&["a"], &[("a", "idle", "idle")], &["a"]).is_empty(), "opened");
        assert!(unseen(&["a"], &[("a", "idle", "working")], &[]).is_empty(), "works again");
        assert_eq!(unseen(&["b"], &[("a", "idle", "idle"), ("b", "idle", "idle")], &[]), ["b"]);
        assert_eq!(unseen(&["srv:x", "local:gone"], &[("local:a", "idle", "idle")], &[]), ["srv:x"], "a daemon that is down keeps its marks");
    }
}
