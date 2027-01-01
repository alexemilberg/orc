//! Wording and state for pull requests in the rail, the same for every code host
//! (`lib/pull-requests.ts`).

use rune::{Color, Icon};

use crate::api::ApiError;
use crate::icons;
use crate::theme::Theme;

use super::workspace::Pull;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PullTone {
    Bad,
    Caution,
    Running,
    Good,
    Merged,
    Neutral,
}

impl PullTone {
    pub fn color(self, t: &Theme) -> Color {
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

impl Pull {
    pub fn failed_checks(&self) -> impl Iterator<Item = &str> {
        self.ci.checks.iter().filter(|c| matches!(c.status.as_str(), "failed" | "cancelled")).map(|c| c.name.as_str())
    }
}

/// What is worth knowing, as short facts: its state when that settles it, else its checks, review and conflicts.
pub fn pull_facts(pr: &Pull) -> Vec<(String, PullTone)> {
    let fact = |label: &str, tone| (label.to_owned(), tone);
    match pr.state.as_str() {
        "merged" => return vec![fact("Merged", PullTone::Merged)],
        "closed" => return vec![fact("Closed", PullTone::Neutral)],
        _ => {}
    }
    let mut facts = vec![fact(if pr.state == "draft" { "Draft" } else { "Open" }, PullTone::Neutral)];
    if pr.mergeability.state == "conflicting" {
        facts.push(fact("Conflicts", PullTone::Bad));
    }
    match (pr.ci.state.as_str(), pr.failed_checks().count()) {
        ("failing", 1) => facts.push(fact("1 check failed", PullTone::Bad)),
        ("failing", n) => facts.push(fact(&format!("{n} checks failed"), PullTone::Bad)),
        ("pending", _) => facts.push(fact("Checks running", PullTone::Running)),
        ("passing", _) => facts.push(fact("Checks passed", PullTone::Good)),
        _ => {}
    }
    match pr.review.decision.as_str() {
        "changes_requested" => facts.push(fact("Changes requested", PullTone::Bad)),
        "review_required" => facts.push(fact("Needs review", PullTone::Caution)),
        "approved" => facts.push(fact("Approved", PullTone::Good)),
        _ => {}
    }
    facts
}

/// The glyph's one colour: the fact that most needs someone. A draft stays quiet unless something is wrong.
pub fn pull_tone(pr: &Pull) -> PullTone {
    let open = pr.state == "open";
    let facts = pull_facts(pr);
    let order = [PullTone::Merged, PullTone::Bad, PullTone::Running, PullTone::Caution];
    let shown = if open { &order[..] } else { &order[..2] };
    shown.iter().copied().find(|tone| facts.iter().any(|(_, t)| t == tone)).unwrap_or(if open { PullTone::Good } else { PullTone::Neutral })
}

/// `#12`, or `owner/name#12` when the chat's pull requests are in several repositories.
pub fn pull_names(prs: &[Pull]) -> Vec<String> {
    let several = prs.iter().any(|p| (&p.host, &p.repo) != (&prs[0].host, &prs[0].repo));
    prs.iter().map(|p| format!("{}#{}", if several { p.repo.as_str() } else { "" }, p.number)).collect()
}

pub fn pull_glyph(state: &str) -> &'static Icon {
    match state {
        "draft" => &icons::GIT_PULL_REQUEST_DRAFT,
        "merged" => &icons::GIT_MERGE,
        "closed" => &icons::GIT_PULL_REQUEST_CLOSED,
        _ => &icons::GIT_PULL_REQUEST,
    }
}

pub fn pull_error(error: &ApiError) -> String {
    match error.code.as_str() {
        "ROUTE_NOT_FOUND" => "This chat's server runs an older orc that cannot show pull requests. Update it to see them.".into(),
        _ => error.message.clone(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn pull(changes: Value) -> Pull {
        let mut v = json!({"repo": "acme/app", "number": 7, "state": "open", "ci": {"state": "unknown"}, "review": {"decision": "none"}, "mergeability": {"state": "unknown"}});
        v.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
        serde_json::from_value(v).unwrap()
    }

    fn failing() -> Value {
        json!({"state": "failing", "checks": [{"name": "test", "status": "failed"}, {"name": "lint", "status": "passed"}]})
    }

    #[test]
    fn names_what_stands_between_one_and_its_merge() {
        let labels = |changes| pull_facts(&pull(changes)).into_iter().map(|(l, _)| l).collect::<Vec<_>>();
        assert_eq!(labels(json!({})), ["Open"]);
        assert_eq!(
            labels(json!({"ci": failing(), "review": {"decision": "changes_requested"}, "mergeability": {"state": "conflicting"}})),
            ["Open", "Conflicts", "1 check failed", "Changes requested"]
        );
        assert_eq!(labels(json!({"state": "draft", "ci": {"state": "pending"}})), ["Draft", "Checks running"]);
        assert_eq!(labels(json!({"state": "merged", "ci": failing()})), ["Merged"]);
    }

    #[test]
    fn the_colour_is_what_most_needs_someone() {
        let tone = |changes| pull_tone(&pull(changes));
        assert_eq!(tone(json!({})), PullTone::Good);
        assert_eq!(tone(json!({"review": {"decision": "review_required"}})), PullTone::Caution);
        assert_eq!(tone(json!({"review": {"decision": "review_required"}, "ci": failing()})), PullTone::Bad);
        assert_eq!(tone(json!({"state": "draft"})), PullTone::Neutral);
        assert_eq!(tone(json!({"state": "draft", "ci": failing()})), PullTone::Bad);
        assert_eq!(tone(json!({"state": "merged", "ci": failing()})), PullTone::Merged);
    }

    #[test]
    fn names_the_repository_only_among_several() {
        assert_eq!(pull_names(&[pull(json!({})), pull(json!({"number": 8}))]), ["#7", "#8"]);
        assert_eq!(pull_names(&[pull(json!({})), pull(json!({"number": 8, "repo": "acme/lib"}))]), ["acme/app#7", "acme/lib#8"]);
    }
}
