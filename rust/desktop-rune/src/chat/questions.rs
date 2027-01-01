//! An approval where the agent asks the user questions (`AgentQuestions.tsx`, `lib/agent-questions.ts`):
//! one group of choices per question, each with an "Other" that takes the user's own words.

use std::collections::HashMap;

use rune::{El, TextEdit, Tx, col, el, row};
use rune_kit::TextInput;
use serde_json::{Map, Value};

use super::Request;
use super::rows::Rows;
use crate::app::App;
use crate::icons;
use crate::theme::{BODY, CAPTION, LABEL, RADIUS, RADIUS_LG, weight};
use crate::ui::{self, Size, Variant, glyph, label};
use crate::wire::{Activity, AgentQuestion, ApprovalOption};

/// What the user has picked for one question so far: the offered labels, and their own words when
/// they chose "Other".
#[derive(Clone, Default)]
pub struct Draft {
    selected: Vec<String>,
    other: bool,
    text: TextEdit,
}

/// Drafts by question.
pub type Drafts = HashMap<String, Draft>;

/// The questions on an approval, or None when it is an ordinary permission request.
pub fn questions_of(a: &Activity) -> Option<&[AgentQuestion]> {
    a.detail.as_ref()?.questions.as_deref().filter(|q| !q.is_empty())
}

impl Draft {
    /// A single choice holds one answer, so picking a label there drops "Other"; a multi-select toggles it.
    fn toggle(&mut self, q: &AgentQuestion, label: &str) {
        if !q.multi_select {
            self.selected = vec![label.to_owned()];
            self.other = false;
        } else if let Some(at) = self.selected.iter().position(|l| l == label) {
            self.selected.remove(at);
        } else {
            self.selected.push(label.to_owned());
        }
    }

    /// On a single choice "Other" replaces the picked label, and stays until a label is picked.
    fn toggle_other(&mut self, q: &AgentQuestion) {
        if q.multi_select {
            self.other = !self.other;
        } else {
            self.other = true;
            self.selected.clear();
        }
    }

    /// None while it has no answer. For a multi-select: the picked labels in the order offered, then the user's words.
    fn answer(&self, q: &AgentQuestion) -> Option<Value> {
        let typed = self.text.text.as_str();
        let own = if self.other { typed.trim() } else { "" };
        if !q.multi_select {
            let picked = if self.other { None } else { self.selected.first().map(String::as_str) };
            return Some(own).filter(|s| !s.is_empty()).or(picked).map(Value::from);
        }
        let mut all: Vec<&str> = q.options.iter().map(|o| o.label.as_str()).filter(|l| self.selected.iter().any(|s| s == l)).collect();
        if !own.is_empty() {
            all.push(own);
        }
        if all.is_empty() { None } else { Some(all.into()) }
    }
}

/// The answers to send, keyed by question, or None until every question has one.
fn build_answers(questions: &[AgentQuestion], drafts: Option<&Drafts>) -> Option<Value> {
    let answer = |q: &AgentQuestion| Some((q.question.clone(), drafts?.get(&q.question)?.answer(q)?));
    questions.iter().map(answer).collect::<Option<Map<_, _>>>().map(Value::Object)
}

/// An answer as one line, for the record of an answered request.
fn answer_text(answer: Option<&Value>) -> String {
    match answer {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(all)) => all.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
        _ => "No answer".into(),
    }
}

fn change(app: &mut App, key: &str, question: &str, f: impl FnOnce(&mut Draft)) {
    f(app.chat.drafts.entry(key.to_owned()).or_default().entry(question.to_owned()).or_default());
    app.chat.revision += 1;
}

fn submit(app: &mut App, request: &Request, questions: &[AgentQuestion], option: &str) {
    if let Some(answers) = build_answers(questions, app.chat.drafts.get(&request.key())) {
        super::decide(app, request, option, Some(answers));
    }
}

impl Rows<'_> {
    pub fn questions(&self, a: &Activity, questions: &[AgentQuestion]) -> El {
        let options = a.detail.as_ref().and_then(|d| d.options.as_deref()).unwrap_or_default();
        if a.status != "pending" {
            return self.answered(a, questions, options);
        }
        let t = self.t;
        let request = Request::new(self.chat, a);
        let key = request.key();
        let drafts = self.app.chat.drafts.get(&key);
        let deciding = self.app.chat.deciding.get(&key).cloned().unwrap_or_default();
        let sending = deciding.option.is_some();
        let allow = options.iter().find(|o| o.kind.starts_with("allow"));
        let skip = options.iter().find(|o| o.kind.starts_with("reject"));
        let ready = build_answers(questions, drafts).is_some();

        let ask = match questions.len() {
            1 => format!("{} has a question", self.agent),
            n => format!("{} has {n} questions", self.agent),
        };
        let mut form = col()
            .role("form")
            .label(format!("Questions from {}", self.agent))
            .w_full()
            .gap(16.0)
            .padding(12.0)
            .radius(RADIUS_LG)
            .fill(t.card)
            .child(row().gap(8.0).center_y().child(glyph(&icons::MESSAGE_CIRCLE_QUESTION_MARK, 16.0, t.in_review)).child(label(ask, BODY, t.text)));
        for (i, q) in questions.iter().enumerate() {
            let draft = drafts.and_then(|d| d.get(&q.question));
            form = form.child(self.question(i, q, draft, sending, &request, questions, allow));
        }

        let text = |o: &ApprovalOption| if deciding.option.as_deref() == Some(&o.id) { "…".to_owned() } else { o.name.clone() };
        let send = {
            let (request, questions, option) = (request.clone(), questions.to_vec(), allow.map(|o| o.id.clone()).unwrap_or_default());
            ui::button(allow.map_or("Submit answers".to_owned(), text), Variant::Primary)
                .size(Size::Sm)
                .disabled(!ready || allow.is_none() || sending)
                .on_press(move |app: &mut App| submit(app, &request, &questions, &option))
                .build(t)
                .key("submit")
        };
        let mut foot = row().w_full().flex_wrap().gap(8.0).pl(24.0).center_y().child(send);
        if let Some(o) = skip {
            let (request, option) = (request.clone(), o.id.clone());
            foot = foot.child(
                ui::button(text(o), Variant::Secondary)
                    .size(Size::Sm)
                    .disabled(sending)
                    .on_press(move |app: &mut App| super::decide(app, &request, &option, None))
                    .build(t)
                    .key("skip"),
            );
        }
        if !ready {
            foot = foot.child(label("Answer every question to submit.", CAPTION, t.muted));
        }
        form = form.child(foot);
        match &deciding.error {
            Some(e) => form.child(ui::error_text(t, e).pl(24.0)),
            None => form,
        }
    }

    #[allow(clippy::too_many_arguments, reason = "one form's parts")]
    fn question(
        &self,
        index: usize,
        q: &AgentQuestion,
        draft: Option<&Draft>,
        sending: bool,
        request: &Request,
        all: &[AgentQuestion],
        allow: Option<&ApprovalOption>,
    ) -> El {
        let t = self.t;
        let mut legend = row().w_full().flex_wrap().gaps(0.0, 8.0).items_baseline().pb(6.0);
        if let Some(header) = &q.header {
            legend = legend.child(label(header.to_uppercase(), CAPTION, t.muted));
        }
        legend = legend.child(label(&q.question, weight(BODY, 500.0), t.text).wrap());
        if q.multi_select {
            legend = legend.child(label("Pick any", CAPTION, t.muted));
        }

        let mut choices = col().w_full().gap(6.0).label(q.question.clone());
        // A single choice is one Tab stop whose arrows pick, as radio buttons are.
        choices = if q.multi_select { choices.role("group") } else { choices.role("radiogroup").focus_group().focus_follows() };
        for o in &q.options {
            let on = draft.is_some_and(|d| d.selected.contains(&o.label));
            let (key, question, name) = (request.key(), q.clone(), o.label.clone());
            choices = choices.child(self.choice(&o.label, o.description.as_deref(), q.multi_select, on, sending, move |app, _| {
                change(app, &key, &question.question, |d| d.toggle(&question, &name));
            }));
        }
        let other = draft.is_some_and(|d| d.other);
        let field = format!("other-{index}");
        let (key, question, focus) = (request.key(), q.clone(), field.clone());
        choices = choices.child(self.choice("Other", Some("Answer in your own words"), q.multi_select, other, sending, move |app, tx| {
            change(app, &key, &question.question, |d| d.toggle_other(&question));
            tx.focus_when_shown(focus.clone(), false);
        }));

        let mut body = col().key(format!("question-{index}")).w_full().pl(24.0).child(legend).child(choices);
        if let Some(d) = draft.filter(|d| d.other) {
            let (key, question) = (request.key(), q.question.clone());
            let (request, questions, option) = (request.clone(), all.to_vec(), allow.map(|o| o.id.clone()).unwrap_or_default());
            let input = TextInput::new(&d.text)
                .placeholder("Your answer")
                .width(None)
                .label(format!("Your answer to: {}", q.question))
                .on_edit(move |app: &mut App| {
                    app.chat.revision += 1;
                    &mut app.chat.drafts.entry(key.clone()).or_default().entry(question.clone()).or_default().text
                })
                .on_submit(move |app: &mut App, _: &mut Tx| submit(app, &request, &questions, &option))
                .build(&t.kit)
                .key(field);
            body = body.child(el().w_full().pl(24.0).pt(6.0).child(input));
        }
        body
    }

    fn choice(&self, name: &str, note: Option<&str>, many: bool, on: bool, off: bool, pick: impl Fn(&mut App, &mut Tx) + 'static) -> El {
        let t = self.t;
        let mark = el().size(14.0, 14.0).center().radius(if many { 3.0 } else { 7.0 });
        let mark = match (many, on) {
            (_, false) => mark.border(1.0, t.muted),
            (true, true) => mark.fill(t.primary).child(glyph(&icons::CHECK, 10.0, t.on_primary)),
            (false, true) => mark.border(1.5, t.primary).child(el().size(7.0, 7.0).radius(3.5).fill(t.primary)),
        };
        let mut words = col().grow(1.0).shrink().gap(2.0).child(label(name, weight(LABEL, 500.0), t.text).wrap());
        if let Some(note) = note {
            words = words.child(label(note, LABEL, t.muted).wrap());
        }
        let line = row()
            .key(format!("choice-{name}"))
            .role(if many { "checkbox" } else { "radio" })
            .label(name.to_owned())
            .checked(on)
            .focusable(true)
            .w_full()
            .gap(10.0)
            .px(8.0)
            .py(6.0)
            .items_start()
            .radius(RADIUS)
            .child(row().h(19.0).center_y().child(mark))
            .child(words);
        let line = if on { line.fill(t.active) } else { line.hover(t.hover) };
        if off { line.disabled(true).opacity(0.5) } else { line.on_press(pick) }
    }

    /// A decided request: what was answered, or that it was skipped or never answered.
    fn answered(&self, a: &Activity, questions: &[AgentQuestion], options: &[ApprovalOption]) -> El {
        let t = self.t;
        let detail = a.detail.as_ref();
        let answers = detail.and_then(|d| d.answers.as_ref());
        let decision = detail.and_then(|d| d.decision.as_deref());
        let allowed = options.iter().any(|o| Some(o.id.as_str()) == decision && o.kind.starts_with("allow"));
        let heading = match (a.status.as_str(), answers) {
            ("resolved", Some(_)) if allowed => "Answered",
            ("resolved", _) => "Skipped",
            _ => "Not answered (the turn ended)",
        };
        let head = row().gap(8.0).center_y().child(glyph(&icons::MESSAGE_CIRCLE_QUESTION_MARK, 14.0, t.muted)).child(label(heading, LABEL, t.muted));
        let body = col().w_full().gap(4.0).child(head);
        let Some(answers) = answers.filter(|_| heading == "Answered") else {
            return body.child(label(&a.summary, LABEL, t.muted).truncate().pl(22.0));
        };
        questions.iter().fold(body, |body, q| {
            body.child(
                row()
                    .w_full()
                    .pl(22.0)
                    .gap(12.0)
                    .items_start()
                    .child(label(q.header.as_ref().unwrap_or(&q.question), LABEL, t.muted).truncate().max_w_frac(0.5))
                    .child(label(answer_text(answers.get(&q.question)), LABEL, t.text).wrap().grow(1.0).shrink().selectable(true)),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{ActivityDetail, QuestionOption};
    use serde_json::json;

    fn question(text: &str, many: bool, labels: &[&str]) -> AgentQuestion {
        let options = labels.iter().map(|l| QuestionOption { label: (*l).into(), description: None }).collect();
        AgentQuestion { question: text.into(), header: None, multi_select: many, options }
    }

    #[test]
    fn a_plain_permission_request_has_no_questions() {
        let with = |questions| Activity { detail: Some(ActivityDetail { questions, ..Default::default() }), ..Default::default() };
        assert!(questions_of(&Activity::default()).is_none());
        assert!(questions_of(&with(Some(vec![]))).is_none());
        assert_eq!(questions_of(&with(Some(vec![question("Q", false, &["A"])]))).map(<[_]>::len), Some(1));
    }

    #[test]
    fn a_single_choice_holds_one_answer_and_other_replaces_it() {
        let q = question("Which database?", false, &["SQLite", "Postgres"]);
        let mut d = Draft::default();
        d.toggle(&q, "SQLite");
        d.toggle(&q, "Postgres");
        assert_eq!(d.answer(&q), Some(json!("Postgres")));
        d.toggle_other(&q);
        assert!(d.selected.is_empty() && d.answer(&q).is_none());
        d.text = TextEdit::new("  DuckDB ");
        assert_eq!(d.answer(&q), Some(json!("DuckDB")));
    }

    #[test]
    fn a_multi_select_answers_in_the_order_offered_with_the_users_words_last() {
        let q = question("Which parts?", true, &["API", "UI", "Tests"]);
        let mut d = Draft::default();
        for l in ["Tests", "API", "UI", "UI"] {
            d.toggle(&q, l);
        }
        assert_eq!(d.answer(&q), Some(json!(["API", "Tests"])));
        d.toggle_other(&q);
        d.text = TextEdit::new("Docs");
        assert_eq!(d.answer(&q), Some(json!(["API", "Tests", "Docs"])));
        assert_eq!(Draft::default().answer(&q), None);
    }

    #[test]
    fn every_question_needs_an_answer() {
        let (one, many) = (question("One?", false, &["A"]), question("Many?", true, &["B"]));
        let mut drafts = Drafts::new();
        drafts.entry("One?".into()).or_default().toggle(&one, "A");
        assert_eq!(build_answers(&[one.clone(), many.clone()], Some(&drafts)), None);
        drafts.entry("Many?".into()).or_default().toggle(&many, "B");
        assert_eq!(build_answers(&[one, many], Some(&drafts)), Some(json!({ "One?": "A", "Many?": ["B"] })));
        assert_eq!(answer_text(Some(&json!(["API", "UI"]))), "API, UI");
        assert_eq!(answer_text(None), "No answer");
    }
}
