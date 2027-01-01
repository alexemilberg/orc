//! What the board shows: every idea and every chat (`lib/board.ts`). A chat started from an idea is one card, the
//! chat's, titled by the idea. A chat's own state decides its lane, so marking it done anywhere moves its card.

use std::collections::{HashMap, HashSet};

use super::ideas::{Closed, Idea, Lane};
use super::time;
use crate::wire::SessionView;

/// How long an idea closed as done stays: as long as a chat marked done waits before it ends.
const DONE_WINDOW_MS: i64 = 12 * 60 * 60 * 1000;

#[derive(Clone, Copy)]
pub enum Card<'a> {
    Idea(&'a Idea),
    Chat(&'a SessionView, Option<&'a Idea>),
}

impl Card<'_> {
    pub fn key(&self) -> String {
        match self {
            Self::Idea(i) => format!("idea:{}", i.id),
            Self::Chat(s, _) => format!("chat:{}", s.id),
        }
    }

    /// The idea's title when it came from one, else the chat's.
    pub fn title(&self) -> String {
        match self {
            Self::Idea(i) | Self::Chat(_, Some(i)) => i.title().to_owned(),
            Self::Chat(s, None) => s.title(),
        }
    }

    pub fn lane(&self) -> Lane {
        match self {
            Self::Idea(i) => i.lane(),
            Self::Chat(s, _) if s.is_terminated || s.ends_at.is_some() => Lane::Done,
            Self::Chat(s, _) if s.done_at.is_some() => Lane::WontDo,
            Self::Chat(..) => Lane::Started,
        }
    }

    /// Whether it can be picked up at all: an ended chat, or an idea whose chat is not loaded, cannot.
    pub fn movable(&self) -> bool {
        match self {
            Self::Idea(i) => i.session_id.is_none(),
            Self::Chat(s, _) => !s.is_terminated,
        }
    }

    /// Anywhere it is not already, but no chat goes back to Ideas. Ideas reorders its own cards.
    pub fn can_drop(&self, lane: Lane) -> bool {
        let reorder = lane == Lane::Ideas && matches!(self, Self::Idea(_));
        self.movable() && (reorder || (lane != Lane::Ideas && self.lane() != lane))
    }

    /// When it last moved, for ordering the closed lanes newest first.
    fn moved_at(&self) -> i64 {
        let at = match self {
            Self::Chat(s, _) => s.ends_at.as_ref().or(s.done_at.as_ref()).unwrap_or(&s.updated_at),
            Self::Idea(i) => i.closed_at.as_ref().or(i.started_at.as_ref()).unwrap_or(&i.created_at),
        };
        time::parse(at).unwrap_or(0)
    }
}

/// An idea closed as done (never started) whose window is over. One with no close time counts from when it was written.
fn done_expired(i: &Idea, now: i64) -> bool {
    i.closed == Some(Closed::Done) && i.session_id.is_none() && time::parse(i.closed_at.as_ref().unwrap_or(&i.created_at)).is_none_or(|t| now - t >= DONE_WINDOW_MS)
}

/// Whether the board no longer needs the idea: its window is over, or its chat has ended. Deleting the second kind keeps
/// a finished idea from coming back as "Chat not loaded" when its daemon is unreachable.
pub fn is_stale(i: &Idea, ended: &HashSet<&str>, now: i64) -> bool {
    done_expired(i, now) || i.session_id.as_deref().is_some_and(|id| ended.contains(id))
}

/// The cards in each lane, in `Lane`'s order. Ideas keep the board's order; Started follows the chat list; Done and
/// Won't do put the latest move first. An idea whose chat is not listed (its daemon is down) stays a card of its own.
///
/// Done is a window for taking things back, not a history: a chat leaves the board once it has ended, and an idea closed
/// as done after its window.
pub fn lanes<'a>(ideas: &'a [Idea], chats: &'a [SessionView], now: i64) -> [Vec<Card<'a>>; 4] {
    let by_chat: HashMap<&str, &Idea> = ideas.iter().filter_map(|i| Some((i.session_id.as_deref()?, i))).collect();
    let listed: HashSet<&str> = chats.iter().map(|s| s.id.as_str()).collect();
    let mut out: [Vec<Card>; 4] = Default::default();
    for s in chats.iter().filter(|s| !s.is_terminated) {
        let card = Card::Chat(s, by_chat.get(s.id.as_str()).copied());
        out[card.lane() as usize].push(card);
    }
    for i in ideas {
        if !i.session_id.as_deref().is_some_and(|id| listed.contains(id)) && !done_expired(i, now) {
            out[i.lane() as usize].push(Card::Idea(i));
        }
    }
    for lane in [Lane::Done, Lane::WontDo] {
        out[lane as usize].sort_by_key(|c| std::cmp::Reverse(c.moved_at()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::ideas::sample;
    use super::*;

    const ALL: [Lane; 4] = [Lane::Ideas, Lane::Started, Lane::Done, Lane::WontDo];

    fn at(s: &str) -> i64 {
        time::parse(s).unwrap()
    }
    fn chat(id: &str) -> SessionView {
        SessionView { id: id.into(), project_id: "local:p".into(), display_name: id.into(), status: "idle".into(), updated_at: "2026-12-19T00:00:00Z".into(), ..Default::default() }
    }
    fn some(s: &str) -> Option<String> {
        Some(s.into())
    }
    fn closed(id: &str, closed: Closed, when: &str) -> Idea {
        Idea { closed: Some(closed), closed_at: some(when), ..sample(id) }
    }
    fn started(id: &str, chat: &str) -> Idea {
        Idea { session_id: some(chat), ..sample(id) }
    }
    fn keys(cards: &[Card]) -> Vec<String> {
        cards.iter().map(Card::key).collect()
    }

    #[test]
    fn every_chat_and_idea_is_in_the_lane_its_state_says() {
        let ideas = [sample("i1"), closed("i2", Closed::WontDo, "2026-12-19T03:00:00Z"), started("i3", "local:c1"), started("i4", "other:c9")];
        let chats = [
            chat("local:c1"),
            SessionView { ends_at: some("2026-12-19T12:00:00Z"), ..chat("local:c2") },
            SessionView { done_at: some("2026-12-19T02:00:00Z"), ..chat("local:c3") },
            // Ended: off the board.
            SessionView { is_terminated: true, ..chat("local:c4") },
        ];
        let l = lanes(&ideas, &chats, at("2026-12-19T04:00:00Z"));
        // The chat started from an idea is one card with the idea's title; one whose chat is not listed stays.
        assert_eq!(l.each_ref().map(|c| keys(c)), [
            vec!["idea:i1"],
            vec!["chat:local:c1", "idea:i4"],
            vec!["chat:local:c2"],
            vec!["idea:i2", "chat:local:c3"],
        ]);
        assert_eq!(l[1][0].title(), "i3");
    }

    #[test]
    fn a_done_idea_leaves_after_twelve_hours_and_a_parked_one_stays() {
        let ideas = [
            closed("recent", Closed::Done, "2026-12-19T10:00:00Z"),
            closed("old", Closed::Done, "2026-12-19T07:59:00Z"),
            closed("set-aside", Closed::WontDo, "2026-12-01T00:00:00Z"),
        ];
        let l = lanes(&ideas, &[], at("2026-12-19T20:00:00Z"));
        assert_eq!((keys(&l[2]), keys(&l[3])), (vec!["idea:recent".into()], vec!["idea:set-aside".into()]));
    }

    #[test]
    fn expired_ideas_and_those_whose_chat_ended_are_stale() {
        let now = at("2026-12-19T20:00:00Z");
        let ideas = [
            closed("expired", Closed::Done, "2026-12-19T07:00:00Z"),
            Idea { closed: Some(Closed::Done), created_at: "2026-12-18T00:00:00Z".into(), ..sample("no-close-time") },
            closed("recent", Closed::Done, "2026-12-19T19:00:00Z"),
            closed("parked", Closed::WontDo, "2026-12-01T00:00:00Z"),
            started("finished", "local:ended"),
            started("running", "local:open"),
            started("unloaded", "other:gone"),
            sample("waiting"),
        ];
        let ended = HashSet::from(["local:ended"]);
        let stale: Vec<&str> = ideas.iter().filter(|i| is_stale(i, &ended, now)).map(|i| i.id.as_str()).collect();
        assert_eq!(stale, ["expired", "no-close-time", "finished"]);
    }

    #[test]
    fn cards_drop_only_where_they_may() {
        let may = |c: Card| ALL.map(|l| c.can_drop(l));
        assert_eq!(may(Card::Chat(&chat("a"), None)), [false, false, true, true]);
        assert_eq!(may(Card::Chat(&SessionView { ends_at: some("t"), ..chat("b") }, None)), [false, true, false, true]);
        assert_eq!(may(Card::Chat(&SessionView { is_terminated: true, ..chat("c") }, None)), [false; 4]);
        assert_eq!(may(Card::Idea(&started("i", "x:y"))), [false; 4]);
        assert_eq!(may(Card::Idea(&sample("i"))), [true; 4]);
    }
}
