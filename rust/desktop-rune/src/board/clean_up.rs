//! "Clean up all" on the Done lane: ends every chat in it now, before its time, and deletes its ideas, after asking once.

use rune::{El, Tx, col};

use super::ideas::{Idea, Lane};
use super::lanes::{Card, lanes};
use super::{change_ideas, time};
use crate::app::App;
use crate::icons;
use crate::theme::Theme;
use crate::ui::{self, Modal, Size, Ui, Variant, button};
use crate::wire::SessionView;

/// The question on screen, or the one closing. It holds what it was asked about, so a card that lands in Done meanwhile is left alone.
pub struct CleanUp {
    chats: Vec<String>,
    ideas: Vec<String>,
    open: bool,
    busy: bool,
    error: Option<String>,
}

/// The ids of the chats and ideas in Done. An idea whose chat is not loaded stays: what became of the chat is not known.
fn in_done(ideas: &[Idea], chats: &[SessionView], now: i64) -> (Vec<String>, Vec<String>) {
    let (mut ends, mut gone) = (Vec::new(), Vec::new());
    for card in &lanes(ideas, chats, now)[Lane::Done as usize] {
        match card {
            Card::Chat(s, _) => ends.push(s.id.clone()),
            Card::Idea(i) if i.session_id.is_none() => gone.push(i.id.clone()),
            Card::Idea(_) => {}
        }
    }
    (ends, gone)
}

/// The lane's button, while there is something to clean up.
pub fn lane_button(t: &Theme, held: &[Card]) -> Option<El> {
    held.iter().any(Card::movable).then(|| {
        button("Clean up all", Variant::Ghost).size(Size::Xs).icon(&icons::TRASH_2).on_press(ask).build(t).key("clean-up-all")
    })
}

fn ask(app: &mut App) {
    let (chats, ideas) = in_done(&app.board.ideas, &app.data.sessions, time::now_ms());
    if !chats.is_empty() || !ideas.is_empty() {
        app.close_menu();
        app.board.clean_up = Some(CleanUp { chats, ideas, open: true, busy: false, error: None });
    }
}

fn cancel(app: &mut App) {
    if let Some(c) = &mut app.board.clean_up {
        c.open &= c.busy;
    }
}

fn confirm(app: &mut App) {
    let Some(c) = app.board.clean_up.as_mut().filter(|c| c.open && !c.busy) else { return };
    // One reopened or ended since the question came up is no longer in Done.
    let (still, done) = in_done(&app.board.ideas, &app.data.sessions, time::now_ms());
    c.chats.retain(|id| still.contains(id));
    c.ideas.retain(|id| done.contains(id));
    (c.busy, c.error) = (true, None);
    let (chats, ideas) = (c.chats.clone(), c.ideas.clone());
    change_ideas(app, |list| list.retain(|i| !ideas.contains(&i.id)));
    app.spawn(
        move |api| chats.into_iter().map(|id| (api.session(&id, "DELETE", "", None).err().map(|e| e.message), id)).collect::<Vec<_>>(),
        finished,
    );
}

/// The chats that could not be ended stay in the question, to try again.
fn finished(app: &mut App, results: Vec<(Option<String>, String)>, tx: &mut Tx) {
    let (mut left, mut why) = (Vec::new(), None);
    for (error, id) in results {
        match error {
            Some(e) => {
                why.get_or_insert(e);
                left.push(id);
            }
            None => app.chat_closed(&id, tx),
        }
    }
    let error = why.map(|e| format!("Could not end {}: {e}", count(left.len(), "chat")));
    match &mut app.board.clean_up {
        Some(c) => {
            (c.busy, c.open) = (false, error.is_some());
            // Done: the words stay as they were while it closes.
            if error.is_some() {
                (c.chats, c.ideas, c.error) = (left, vec![], error);
            }
        }
        // The page was left meanwhile.
        None => {
            if let Some(e) = error {
                eprintln!("{e}");
            }
        }
    }
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// What the question says will happen to this many chats and ideas.
fn words(chats: usize, ideas: usize) -> String {
    let mut out = Vec::new();
    if chats > 0 {
        out.push(format!(
            "{} will end now instead of later: the agents stop and the worktrees are removed. Worktrees with uncommitted changes are kept, and so are branches with commits. You can still read the conversations, but you cannot send to them again.",
            count(chats, "chat")
        ));
    }
    if ideas > 0 {
        out.push(format!("{} will be deleted from the board.", count(ideas, "idea")));
    }
    out.join(" ")
}

pub fn show(app: &App, ui: &mut Ui) {
    let Some(c) = &app.board.clean_up else { return };
    let mut body = col().w_full();
    if let Some(e) = &c.error {
        body = body.child(ui::error_text(&ui.t, e));
    }
    let go = if c.busy { "Cleaning up…" } else { "Clean up all" };
    let buttons = vec![
        button("Cancel", Variant::Secondary).size(Size::Sm).disabled(c.busy).on_press(cancel).build(&ui.t).key("clean-up-cancel"),
        button(go, Variant::Primary).size(Size::Sm).disabled(c.busy).on_press(confirm).build(&ui.t).key("clean-up-go"),
    ];
    let description = Some(words(c.chats.len(), c.ideas.len())).filter(|w| !w.is_empty());
    let modal = Modal { key: "clean-up-dialog", title: "Clean up everything in Done?".into(), description, width: 448.0, open: c.open };
    modal.show(ui, |app, _| cancel(app), body, buttons);
}

#[cfg(test)]
mod tests {
    use super::super::ideas::{Closed, sample};
    use super::*;

    #[test]
    fn takes_only_what_is_in_done() {
        let at = |s: &str| Some(s.to_owned());
        let chat = |id: &str| SessionView { id: id.into(), ..Default::default() };
        let chats = [
            chat("open"),
            SessionView { ends_at: at("2026-12-19T12:00:00Z"), ..chat("done") },
            SessionView { done_at: at("2026-12-19T02:00:00Z"), ..chat("archived") },
            SessionView { is_terminated: true, ends_at: at("2026-12-19T12:00:00Z"), ..chat("ended") },
        ];
        let closed = |id: &str, closed| Idea { closed: Some(closed), closed_at: at("2026-12-19T03:00:00Z"), ..sample(id) };
        let ideas = [
            sample("waiting"),
            closed("finished", Closed::Done),
            closed("parked", Closed::WontDo),
            Idea { session_id: at("other:gone"), ..closed("unloaded", Closed::Done) },
        ];
        let now = time::parse("2026-12-19T04:00:00Z").unwrap();
        assert_eq!(in_done(&ideas, &chats, now), (vec!["done".to_owned()], vec!["finished".to_owned()]));
    }

    #[test]
    fn says_what_goes() {
        assert!(words(1, 0).starts_with("1 chat will end now"));
        assert_eq!(words(0, 2), "2 ideas will be deleted from the board.");
        assert!(words(3, 1).ends_with("1 idea will be deleted from the board."));
    }
}
