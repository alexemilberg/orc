//! The agents the chat's agent started (`lib/sub-agents.ts`). The daemon notes each on the call that started it
//! (`detail.agent`), and that call on every step it takes (`detail.parentToolCallId`).

use std::collections::HashMap;

use serde_json::Value;

use crate::inspector::time::{duration, parse_ms};
use crate::wire::{Activity, Conversation, Message, Turn};

/// The activity kind of what a sub-agent says.
const MESSAGE: &str = "agent_message";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Running,
    Completed,
    Failed,
    Stopped,
}

#[derive(Debug)]
pub struct SubAgent<'a> {
    /// The activity of the call that started it.
    pub id: &'a str,
    pub title: &'a str,
    /// What kind of agent it is, as the agent names it (`Explore`, `explorer`).
    pub kind: Option<&'a str>,
    pub model: Option<&'a str>,
    pub state: State,
    /// What it was told to do.
    prompt: Option<&'a str>,
    /// Its last words, or why it failed.
    report: Option<&'a str>,
    started: &'a str,
    ended: Option<&'a str>,
    /// What it did, said and thought, in order.
    steps: Vec<&'a Activity>,
}

fn filled(s: &str) -> Option<&str> {
    Some(s).filter(|s| !s.trim().is_empty())
}

fn words(v: Option<&Value>) -> Option<&str> {
    filled(v?.as_str()?)
}

fn detail<'a>(a: &'a Activity, name: &str) -> Option<&'a Value> {
    a.detail.as_ref()?.other.get(name)
}

fn said(a: &Activity) -> Option<&str> {
    filled(a.detail.as_ref()?.text.as_deref()?)
}

/// The call whose sub-agent took this step.
fn parent_call(a: &Activity) -> Option<&str> {
    words(detail(a, "parentToolCallId"))
}

/// A step a sub-agent took after the turn that started it. It has no place in the conversation: only its own tab shows it.
pub fn is_late_step(a: &Activity) -> bool {
    a.turn_id.is_none() && parent_call(a).is_some()
}

/// One in the background goes by its own state, any other by its call. Without a running agent nothing works.
fn state_of(a: &Activity, agent: &Value, alive: bool) -> State {
    let state = if agent["background"] == true { agent["state"].as_str().unwrap_or_default() } else { &a.status };
    match state {
        "running" | "pending" if alive => State::Running,
        "completed" => State::Completed,
        "failed" => State::Failed,
        _ => State::Stopped,
    }
}

/// The chat's sub-agents, the newest first.
pub fn sub_agents(c: &Conversation) -> Vec<SubAgent<'_>> {
    let mut calls: Vec<(&Activity, &Value)> = c.activities.iter().filter_map(|a| Some((a, detail(a, "agent").filter(|v| v.is_object())?))).collect();
    if calls.is_empty() {
        return Vec::new();
    }
    calls.sort_by_key(|(a, _)| std::cmp::Reverse(a.sequence));
    let mut steps: HashMap<&str, Vec<&Activity>> = HashMap::new();
    for a in &c.activities {
        if let Some(call) = parent_call(a) {
            steps.entry(call).or_default().push(a);
        }
    }
    steps.values_mut().for_each(|s| s.sort_by_key(|a| a.sequence));
    let alive = matches!(c.controller.as_str(), "ready" | "busy");
    calls
        .into_iter()
        .map(|(a, agent)| SubAgent {
            id: &a.id,
            title: words(agent.get("name")).unwrap_or(&a.summary),
            kind: words(agent.get("type")),
            model: words(agent.get("model")),
            state: state_of(a, agent, alive),
            // Codex gives the prompt as the call's text.
            prompt: words(detail(a, "rawInput").and_then(|i| i.get("prompt"))).or_else(|| said(a).filter(|_| agent["background"] == true)),
            report: words(agent.get("report")).or_else(|| said(a).filter(|_| a.status == "failed")),
            started: &a.created_at,
            ended: words(agent.get("endedAt")),
            steps: words(detail(a, "toolCallId")).and_then(|call| steps.get(call)).cloned().unwrap_or_default(),
        })
        .collect()
}

impl SubAgent<'_> {
    pub fn is_running(&self) -> bool {
        self.state == State::Running
    }

    /// What a working agent does right now: the newest step still running, else the newest.
    pub fn current_step(&self) -> Option<&str> {
        let mut calls = self.steps.iter().rev().filter(|a| !matches!(a.activity_kind.as_str(), MESSAGE | "reasoning"));
        let newest = calls.clone().next();
        calls.find(|a| a.status == "running").or(newest).map(|a| a.summary.as_str())
    }

    /// How it is doing and for how long: "Working 1m 05s", "Done in 40s".
    pub fn progress(&self, now: i64) -> String {
        let (name, link) = match self.state {
            State::Running => ("Working", ""),
            State::Completed => ("Done", "in "),
            State::Failed => ("Failed", "after "),
            State::Stopped => ("Stopped", "after "),
        };
        let end = if self.is_running() { Some(now) } else { self.ended.and_then(parse_ms) };
        match end.zip(parse_ms(self.started)) {
            Some((end, start)) => format!("{name} {link}{}", duration(end - start)),
            None => name.to_owned(),
        }
    }

    /// Its work as a conversation of its own, so that it reads like any chat: its task is the user's message, and all it
    /// did is one turn. The report comes last, unless it is what the agent said last anyway.
    pub fn conversation(&self) -> Conversation {
        let turn_id = || Some(self.id.to_owned());
        let first = self.steps.first().map_or(1, |a| a.sequence) - 1;
        let last = self.steps.last().map_or(first, |a| a.sequence) + 1;
        let message = |id: String, sequence, role: &str, text: &str, at: &str| Message {
            id, sequence, revision: 1, role: role.into(), origin: "provider".into(), text: text.into(), created_at: at.into(), turn_id: turn_id(),
            ..Default::default()
        };
        let task = self.prompt.map(|p| message(format!("{}-task", self.id), first, "user", p, self.started));
        let (spoken, work): (Vec<&Activity>, Vec<&Activity>) = self.steps.iter().partition(|a| a.activity_kind == MESSAGE);
        let last_words = spoken.last().and_then(|a| said(a)).map(str::trim);
        let report = self.report.filter(|r| self.state != State::Failed && Some(r.trim()) != last_words);
        let report = report.map(|r| message(format!("{}-report", self.id), last, "assistant", r, self.ended.unwrap_or(self.started)));
        let spoken = spoken.iter().map(|a| Message { revision: a.revision, ..message(a.id.clone(), a.sequence, "assistant", said(a).unwrap_or_default(), &a.created_at) });
        let turn = Turn {
            id: self.id.to_owned(),
            state: match self.state {
                State::Running => "running",
                State::Completed => "completed",
                State::Failed => "failed",
                State::Stopped => "interrupted",
            }
            .into(),
            requested_at: self.started.to_owned(),
            started_at: Some(self.started.to_owned()),
            completed_at: self.ended.map(str::to_owned),
            error_message: self.report.filter(|_| self.state == State::Failed).map(str::to_owned),
            anchor_sequence: first,
            ..Default::default()
        };
        Conversation {
            turns: vec![turn],
            messages: task.into_iter().chain(spoken).chain(report).collect(),
            // Given the turn, also those that have none in the chat.
            activities: work.into_iter().map(|a| Activity { turn_id: turn_id(), ..a.clone() }).collect(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::timeline::{self, Entry, What};
    use super::*;

    fn act(id: &str, sequence: i64, status: &str, detail: Value) -> Activity {
        serde_json::from_value(json!({"id": id, "sequence": sequence, "revision": 1, "activityKind": "command", "status": status, "summary": id, "createdAt": "2026-12-31T10:00:00Z", "turnId": "t1", "detail": detail})).unwrap()
    }

    fn step(id: &str, sequence: i64, status: &str) -> Activity {
        act(id, sequence, status, json!({"parentToolCallId": "a1"}))
    }

    fn says(id: &str, sequence: i64, text: &str) -> Activity {
        Activity { activity_kind: MESSAGE.into(), turn_id: None, ..act(id, sequence, "completed", json!({"parentToolCallId": "a1", "text": text})) }
    }

    fn look(agent: Value) -> Activity {
        act("look", 1, "completed", json!({"toolCallId": "a1", "rawInput": {"prompt": "Look around"}, "agent": agent}))
    }

    fn working() -> Activity {
        look(json!({"type": "Explore", "background": true, "state": "running"}))
    }

    fn talk(activities: Vec<Activity>) -> Conversation {
        Conversation { controller: "ready".into(), activities, ..Default::default() }
    }

    /// What the agent's tab shows: words, or the kind of a row that is not words.
    fn reads(c: &Conversation) -> Vec<String> {
        let own = sub_agents(c)[0].conversation();
        let name = |e: &Entry| match e {
            Entry::Item(i) => match i.what {
                What::Message(m) => own.messages[m].text.clone(),
                What::TurnEnd(t) => own.turns[t].error_message.clone().unwrap_or_else(|| "end".into()),
                What::Activity(a) => own.activities[a].id.clone(),
            },
            Entry::Work { items, .. } => format!("work {}", items.len()),
            e => e.key().to_owned(),
        };
        timeline::present(&own, timeline::build(&own)).iter().map(name).collect()
    }

    #[test]
    fn lists_the_newest_first_each_with_its_own_steps() {
        let c = talk(vec![working(), step("read", 2, "running"), step("list", 3, "completed"), act("fix", 4, "running", json!({"toolCallId": "a2", "agent": {}}))]);
        let agents = sub_agents(&c);
        assert_eq!(agents.iter().map(|a| (a.title, a.state, a.steps.len())).collect::<Vec<_>>(), [("fix", State::Running, 0), ("look", State::Running, 2)]);
        assert_eq!((agents[1].kind, agents[1].prompt, agents[1].current_step()), (Some("Explore"), Some("Look around"), Some("read")));
        assert!(sub_agents(&talk(vec![step("read", 2, "running")])).is_empty());
    }

    #[test]
    fn goes_by_the_call_or_in_the_background_by_its_own_state() {
        let of = |status: &str, agent: Value| sub_agents(&talk(vec![act("x", 1, status, json!({"agent": agent}))]))[0].state;
        assert_eq!(of("failed", json!({})), State::Failed);
        assert_eq!(of("cancelled", json!({})), State::Stopped);
        assert_eq!(of("pending", json!({})), State::Running);
        assert_eq!(of("cancelled", json!({"background": true, "state": "completed"})), State::Completed);
        let asleep = Conversation { controller: "hibernated".into(), ..talk(vec![working()]) };
        assert_eq!(sub_agents(&asleep)[0].state, State::Stopped);
    }

    #[test]
    fn says_how_long_it_has_been_at_it() {
        let now = parse_ms("2026-12-31T10:01:05Z").unwrap();
        let of = |agent: Value| sub_agents(&talk(vec![look(agent)]))[0].progress(now);
        assert_eq!(of(json!({"background": true, "state": "running"})), "Working 1m 05s");
        assert_eq!(of(json!({"endedAt": "2026-12-31T10:00:40Z"})), "Done in 40s");
        assert_eq!(of(json!({"background": true, "state": "stopped", "endedAt": "2026-12-31T10:00:02Z"})), "Stopped after 2s");
        assert_eq!(of(json!({})), "Done");
    }

    #[test]
    fn reads_as_a_conversation_the_task_the_work_the_answer() {
        let done = |state: &str, report: &str| {
            let agent = json!({"background": true, "state": state, "report": report});
            talk(vec![look(agent), step("read", 2, "completed"), step("list", 3, "completed"), says("m1", 4, "Found it")])
        };
        assert_eq!(reads(&done("completed", "Found it")), ["Look around", "work 2", "Found it"]);
        assert_eq!(reads(&done("completed", "The report")), ["Look around", "work 2", "Found it", "The report"]);
        assert_eq!(reads(&done("failed", "Out of tokens")), ["Look around", "work 2", "Found it", "Out of tokens"]);
        assert_eq!(sub_agents(&done("completed", ""))[0].current_step(), Some("list"));
    }

    #[test]
    fn what_it_did_after_the_turn_stays_out_of_the_chat() {
        let late = Activity { turn_id: None, ..step("late", 5, "completed") };
        let c = talk(vec![working(), step("read", 2, "running"), says("m1", 4, "Hm"), late]);
        assert_eq!(timeline::build(&c).iter().map(|i| i.key.as_str()).collect::<Vec<_>>(), ["look", "read"]);
        assert_eq!(sub_agents(&c)[0].steps.len(), 3);
    }
}
