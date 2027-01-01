//! The ideas on the board: notes to start a chat from later (`lib/ideas.ts`). App-wide, so they live in the app's
//! preferences. An idea waits in Ideas until a chat is started from it; it then remembers that chat.

use std::hash::{BuildHasher, RandomState};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::time;
use crate::prefs::Prefs;

pub const KEY: &str = "orc.board.ideas";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Closed {
    Done,
    WontDo,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lane {
    Ideas,
    Started,
    Done,
    WontDo,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Idea {
    pub id: String,
    /// The note, and the chat's first message once it starts.
    pub text: String,
    /// The project to start it in, when chosen; otherwise asked for at start.
    pub project_id: Option<String>,
    pub created_at: String,
    /// The chat started from it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    /// Taken off the board as done or as not going to be done, until reopened.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed: Option<Closed>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<String>,
}

impl Idea {
    pub fn new(text: &str, project_id: Option<String>) -> Self {
        let random = || RandomState::new().hash_one(0u8);
        let id = format!("{:016x}{:016x}", random(), random());
        Self { id, text: text.trim().to_owned(), project_id, created_at: time::iso(time::now_ms()), ..Self::default() }
    }

    pub fn lane(&self) -> Lane {
        match self.closed {
            Some(Closed::Done) => Lane::Done,
            Some(Closed::WontDo) => Lane::WontDo,
            None if self.session_id.is_some() => Lane::Started,
            None => Lane::Ideas,
        }
    }

    /// The first non-empty line: the card's title.
    pub fn title(&self) -> &str {
        self.text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default()
    }

    /// Everything after the title line: the card's muted body.
    pub fn body(&self) -> &str {
        self.text.trim().split_once('\n').map_or("", |(_, rest)| rest.trim())
    }

    fn reopen(&mut self) {
        (self.closed, self.closed_at) = (None, None);
    }
}

/// An idea's text from its title and description, which `title` and `body` split again.
pub fn join(title: &str, body: &str) -> String {
    let title = title.split('\n').map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
    match body.trim() {
        "" => title,
        body => format!("{title}\n\n{body}"),
    }
}

fn to_front(list: &mut Vec<Idea>, id: &str, change: impl FnOnce(&mut Idea)) {
    if let Some(at) = list.iter().position(|i| i.id == id) {
        let mut idea = list.remove(at);
        change(&mut idea);
        list.insert(0, idea);
    }
}

/// Moves the idea in front of `before`, or to the end when that is None.
pub fn move_before(list: &mut Vec<Idea>, id: &str, before: Option<&str>) {
    if before == Some(id) {
        return;
    }
    let Some(at) = list.iter().position(|i| i.id == id) else { return };
    let idea = list.remove(at);
    let to = before.and_then(|b| list.iter().position(|i| i.id == b)).unwrap_or(list.len());
    list.insert(to, idea);
}

/// The idea's chat has started: it moves to Started, newest first. `project` is None while the chat is not listed yet.
pub fn mark_started(list: &mut Vec<Idea>, id: &str, project: Option<String>, session: &str, now: String) {
    to_front(list, id, |i| {
        i.reopen();
        i.project_id = project.or(i.project_id.take());
        (i.session_id, i.started_at) = (Some(session.to_owned()), Some(now));
    });
}

/// Takes the idea off the board: it moves to that lane, newest first.
pub fn close(list: &mut Vec<Idea>, id: &str, closed: Closed, now: String) {
    to_front(list, id, |i| (i.closed, i.closed_at) = (Some(closed), Some(now)));
}

/// Puts a closed idea back: to Started when it has a chat, otherwise to Ideas. It keeps its place in the list.
pub fn reopen(list: &mut [Idea], id: &str) {
    if let Some(i) = list.iter_mut().find(|i| i.id == id) {
        i.reopen();
    }
}

/// Reads the stored list, keeping only well-formed ideas.
pub fn read(prefs: &Prefs) -> Vec<Idea> {
    parse(prefs.get(KEY).unwrap_or_default())
}

fn parse(stored: Value) -> Vec<Idea> {
    // The Electron app keeps the list as text.
    let stored = match stored {
        Value::String(s) => serde_json::from_str(&s).unwrap_or_default(),
        v => v,
    };
    let Value::Array(all) = stored else { return vec![] };
    all.iter()
        .filter_map(|v| {
            let text = |key: &str| v[key].as_str().map(str::to_owned);
            let session_id = text("sessionId");
            let closed = Closed::deserialize(&v["closed"]).ok();
            Some(Idea {
                id: text("id")?,
                text: text("text")?,
                created_at: text("createdAt")?,
                project_id: text("projectId"),
                started_at: session_id.as_ref().and_then(|_| text("startedAt")),
                session_id,
                closed,
                closed_at: closed.and_then(|_| text("closedAt")),
            })
        })
        .collect()
}

#[cfg(test)]
pub fn sample(id: &str) -> Idea {
    Idea { id: id.into(), text: id.into(), created_at: "2026-12-19T00:00:00Z".into(), ..Idea::default() }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn list(ids: &str) -> Vec<Idea> {
        ids.chars().map(|c| sample(&c.to_string())).collect()
    }
    fn ids(list: &[Idea]) -> String {
        list.iter().map(|i| i.id.as_str()).collect()
    }

    #[test]
    fn a_title_and_description_split_back_the_same() {
        let idea = |text: &str| Idea { text: text.into(), ..sample("a") };
        let i = idea("\n  Fix the login  \nIt fails on Safari\n\nand Edge");
        assert_eq!((i.title(), i.body()), ("Fix the login", "It fails on Safari\n\nand Edge"));
        assert_eq!(idea("Only a title").body(), "");
        let text = join("  Fix the login ", "\nIt fails on Safari\n\nand Edge\n");
        assert_eq!(text, "Fix the login\n\nIt fails on Safari\n\nand Edge");
        assert_eq!((idea(&text).title(), idea(&text).body()), ("Fix the login", "It fails on Safari\n\nand Edge"));
        assert_eq!(join("Only a title", "  "), "Only a title");
    }

    #[test]
    fn an_idea_moves_in_front_of_another_or_to_the_end() {
        for (id, before, want) in [("c", Some("a"), "cab"), ("a", Some("c"), "bac"), ("a", None, "bca"), ("b", Some("b"), "abc"), ("x", Some("a"), "abc")] {
            let mut l = list("abc");
            move_before(&mut l, id, before);
            assert_eq!(ids(&l), want, "{id} before {before:?}");
        }
    }

    #[test]
    fn starting_an_idea_moves_it_to_the_top_of_started_and_opens_it() {
        let mut l = list("ab");
        close(&mut l, "b", Closed::WontDo, "t".into());
        mark_started(&mut l, "b", Some("local:p".into()), "local:s", "u".into());
        assert_eq!((ids(&l).as_str(), l[0].lane(), l[1].lane()), ("ba", Lane::Started, Lane::Ideas));
        assert_eq!((l[0].project_id.as_deref(), l[0].session_id.as_deref(), l[0].closed), (Some("local:p"), Some("local:s"), None));
    }

    #[test]
    fn a_closed_idea_reopens_to_where_it_came_from() {
        let mut l = list("ab");
        l[1].session_id = Some("local:s".into());
        close(&mut l, "b", Closed::Done, "t1".into());
        assert_eq!((ids(&l).as_str(), l[0].lane()), ("ba", Lane::Done));
        close(&mut l, "a", Closed::WontDo, "t2".into());
        assert_eq!((l[0].lane(), l[0].closed_at.as_deref()), (Lane::WontDo, Some("t2")));
        reopen(&mut l, "b");
        reopen(&mut l, "a");
        assert_eq!((l[1].lane(), l[1].closed_at.as_deref(), l[0].lane()), (Lane::Started, None, Lane::Ideas));
    }

    #[test]
    fn reads_only_well_formed_ideas_also_as_the_electron_app_stored_them() {
        assert!(parse(Value::Null).is_empty() && parse(json!("not json")).is_empty() && parse(json!({"id": "a"})).is_empty());
        let stored = json!([
            {"id": "a", "text": "x", "createdAt": "t", "projectId": 3},
            {"id": "b", "text": "y", "createdAt": "t", "projectId": "local:p", "sessionId": "local:s", "startedAt": "u", "closed": "wont_do"},
            {"id": "c", "createdAt": "t"},
            null,
        ]);
        let read = parse(stored.clone());
        assert_eq!((ids(&read).as_str(), &read[0].project_id, read[1].closed), ("ab", &None, Some(Closed::WontDo)));
        assert_eq!(parse(json!(stored.to_string())), read);
        assert_eq!(parse(serde_json::to_value(&read).unwrap()), read);
    }
}
