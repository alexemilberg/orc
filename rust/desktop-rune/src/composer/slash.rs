//! The `/` menu of a message box: when it opens, what it lists and what a pick writes
//! (`lib/slash-commands.ts`, `SlashCommandMenu.tsx`).

use rune::{Cx, Key, KeyEvent, ScrollSpec, Tx, col, row};
use rune_kit::{Placement, popover};

use super::Source;
use crate::app::App;
use crate::icons;
use crate::theme::{CONTROL, MICRO, RADIUS, RADIUS_LG};
use crate::ui::{Ui, glyph, label};
use crate::wire::Skill;
use crate::ui::Scrolls as _;

/// A box's menu, beside its text.
#[derive(Default)]
pub struct Menu {
    /// The highlighted command by name, so a list that reloads keeps it.
    highlighted: Option<String>,
    /// Escape closes the menu for this exact message; typing opens it again.
    dismissed: Option<String>,
    query: Option<String>,
}

/// What is typed after a leading slash, up to the caret, while the caret is in the first word.
/// A second slash is a path, not a command.
fn slash_query(text: &str, caret: usize) -> Option<&str> {
    let typed = text.get(1..caret).filter(|_| text.starts_with('/'))?;
    (!typed.contains(|c: char| c.is_whitespace() || c == '/')).then_some(typed)
}

/// The commands matching `query`: the name in full, names that start with it, names that contain it, then
/// descriptions that do, each in the agent's order.
fn matching<'a>(all: &'a [Skill], query: &str) -> Vec<&'a Skill> {
    let q = query.to_lowercase();
    let rank = |s: &Skill| {
        let name = s.name.to_lowercase();
        if name == q {
            Some(0)
        } else if name.starts_with(&q) {
            Some(1)
        } else if name.contains(&q) {
            Some(2)
        } else {
            s.description.as_ref().is_some_and(|d| d.to_lowercase().contains(&q)).then_some(3)
        }
    };
    let mut ranked: Vec<_> = all.iter().filter_map(|s| rank(s).map(|r| (r, s))).collect();
    if !q.is_empty() {
        ranked.sort_by_key(|(r, _)| *r);
    }
    ranked.into_iter().map(|(_, s)| s).collect()
}

/// Whether Enter writes the highlighted command rather than sends: only when its name contains what was typed and is
/// not exactly it.
fn enter_picks(query: &str, name: &str) -> bool {
    let (query, name) = (query.to_lowercase(), name.to_lowercase());
    query != name && name.contains(&query)
}

/// The message with its first word replaced by `/name `, and where the caret goes.
fn apply_command(text: &str, name: &str) -> (String, usize) {
    let rest = text.trim_start_matches(|c: char| !c.is_whitespace()).trim_start_matches(|c: char| c.is_whitespace() && c != '\n');
    let head = format!("/{name} ");
    (format!("{head}{rest}"), head.len())
}

/// The rows on screen in a box, and which is highlighted; empty while the menu is closed.
fn rows<'a>(app: &'a App, key: &str, source: &Source) -> (Vec<&'a Skill>, usize) {
    let Some(d) = app.composer.drafts.get(key).filter(|d| d.edit.focused) else { return (vec![], 0) };
    let query = slash_query(&d.edit.text, d.edit.focus).filter(|_| d.slash.dismissed.as_deref() != Some(&d.edit.text));
    let (Some(query), Some(all)) = (query, app.composer.skills.get(source)) else { return (vec![], 0) };
    let items = matching(&all.skills, query);
    let at = items.iter().position(|s| Some(&s.name) == d.slash.highlighted.as_ref()).unwrap_or(0);
    (items, at)
}

/// Follows the text and the caret: each time the menu opens, the list loads again.
pub fn follow(app: &mut App, key: &str, source: &Source) {
    let Some(d) = app.composer.drafts.get_mut(key) else { return };
    if d.slash.dismissed.as_ref().is_some_and(|t| *t != d.edit.text) {
        d.slash.dismissed = None;
    }
    let query = slash_query(&d.edit.text, d.edit.focus).map(str::to_owned);
    if d.slash.query == query {
        return;
    }
    // Typing starts again from the best match.
    d.slash.highlighted = None;
    let opens = d.slash.query.is_none();
    d.slash.query = query;
    if opens {
        super::load_skills(app, source);
    }
}

/// Keys the menu takes before the text does.
pub fn on_key(app: &mut App, key: &str, source: &Source, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let (items, at) = rows(app, key, source);
    let Some(target) = items.get(at).map(|s| s.name.clone()) else { return false };
    let step = |by: usize| items[(at + by) % items.len()].name.clone();
    let next = match ev.key {
        Key::Down => step(1),
        Key::Up => step(items.len() - 1),
        Key::Enter | Key::Tab if !ev.mods.shift => {
            let d = &app.composer.drafts[key];
            let query = d.slash.query.clone().unwrap_or_default();
            // Enter sends a command typed in full; Tab moves on from one.
            let picks = if ev.key == Key::Enter { enter_picks(&query, &target) } else { query != target };
            if d.edit.is_composing() || !picks {
                return false;
            }
            pick(app, key, &target, tx);
            return true;
        }
        Key::Escape => {
            if let Some(d) = app.composer.drafts.get_mut(key) {
                d.slash.dismissed = Some(d.edit.text.clone());
            }
            return true;
        }
        _ => return false,
    };
    tx.scroll_into_view_in(format!("{key}-slash"), format!("slash-{next}"));
    if let Some(d) = app.composer.drafts.get_mut(key) {
        d.slash.highlighted = Some(next);
    }
    true
}

fn pick(app: &mut App, key: &str, name: &str, tx: &mut Tx) {
    let Some(d) = app.composer.drafts.get_mut(key) else { return };
    let (text, caret) = apply_command(&d.edit.text, name);
    d.edit.replace_text(text);
    d.edit.set_caret(caret);
    d.slash = Menu::default();
    super::focus_box(key, tx);
}

pub fn panel_key(key: &str) -> String {
    format!("{key}-slash")
}

/// Draws the menu against the box: over it, or under one near the top of a page. The text keeps focus.
pub fn show(app: &App, cx: &mut Cx<App>, ui: &mut Ui, key: &str, source: &Source, above: bool) {
    let (items, at) = rows(app, key, source);
    if items.is_empty() {
        return;
    }
    let t = ui.t.clone();
    let room = cx.layout(key).map_or(480.0_f32, |r| r[2]);
    let mut list = col().w_full().gap(1.0).role("listbox").label("Slash commands");
    for (i, s) in items.iter().enumerate() {
        let active = i == at;
        let ink = if active { t.text } else { t.muted };
        let mut name = row().shrink().max_w(room.min(480.0) * 0.6).gap(4.0).child(label(format!("/{}", s.name), CONTROL, t.text).truncate().shrink());
        if let Some(hint) = &s.input_hint {
            name = name.child(label(hint, CONTROL, t.passive).truncate().shrink());
        }
        let mut line = row().key(format!("slash-{}", s.name)).role("option").label(format!("/{}", s.name)).a11y_selected(active).w_full().px(8.0).py(6.0).gap(10.0).radius(RADIUS).center_y();
        let mut words = row().grow(1.0).shrink().gap(8.0).child(name);
        if let Some(d) = &s.description {
            words = words.child(label(d, CONTROL, ink).truncate().grow(1.0).shrink());
        }
        line = line.child(words);
        if active {
            line = line.fill(t.hover).child(glyph(&icons::CORNER_DOWN_LEFT, 12.0, ink).label("Press Enter or Tab to insert"));
        }
        let (own, name) = (key.to_owned(), s.name.clone());
        let (hover_key, hover_name) = (own.clone(), name.clone());
        list = list.child(
            line.preserve_focus_on_press(true)
                .on_press(move |app: &mut App, tx: &mut Tx| pick(app, &own, &name, tx))
                .on_pointer_move(move |app: &mut App, _| {
                    if let Some(d) = app.composer.drafts.get_mut(&hover_key) {
                        d.slash.highlighted = Some(hover_name.clone());
                    }
                }),
        );
    }
    let mut panel = col().w(room.min(480.0)).max_h(320.0).padding(4.0).gap(1.0).preserve_focus_on_press(true).scroll(ScrollSpec { stick_bottom: false });
    // No chat here has run yet: the list is another project's, whose skills may not exist here.
    if app.composer.skills.get(source).is_some_and(|s| s.from_other_project) {
        panel = panel.child(row().px(8.0).py(6.0).child(label("From a chat in another project; some may not apply here", MICRO, t.passive)));
    }
    let panel = popover::raised(&t.kit, panel.child(list).bar(&t), RADIUS_LG).key(panel_key(key));
    let place = if above { Placement::TopStart } else { Placement::BottomStart };
    ui.layer.push(popover::anchored(&t.kit, panel, key, place, 6.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(name: &str, description: &str) -> Skill {
        Skill { name: name.into(), description: Some(description.into()), ..Default::default() }
    }

    fn names(all: &[Skill], q: &str) -> Vec<String> {
        matching(all, q).iter().map(|s| s.name.clone()).collect()
    }

    #[test]
    fn opens_for_a_slash_at_the_very_start() {
        let query = |text, caret| slash_query(text, caret);
        assert_eq!([query("/", 1), query("/com", 4), query("/compact", 3)], [Some(""), Some("com"), Some("co")]);
        for (text, caret) in [("/compact now", 12), ("/compact ", 9), ("/compact\n", 9), ("", 0), (" /compact", 9), ("run /compact", 12), ("/compact", 0), ("/usr/bin", 8)] {
            assert_eq!(query(text, caret), None, "{text:?}");
        }
    }

    #[test]
    fn ranks_names_before_descriptions() {
        let all = [command("review", "Review the branch"), command("compact", "Clear history but keep a summary"), command("pr-comments", "Get comments"), command("mcp:fetch", "")];
        assert_eq!(names(&all, ""), ["review", "compact", "pr-comments", "mcp:fetch"]);
        assert_eq!(names(&all, "c"), ["compact", "pr-comments", "mcp:fetch", "review"]);
        assert_eq!(names(&all, "SUMMARY"), ["compact"]);
        assert!(names(&all, "zzz").is_empty());
        assert_eq!(names(&[command("review-pr", ""), command("review", "")], "Review"), ["review", "review-pr"]);
    }

    #[test]
    fn enter_completes_a_part_of_a_name_only() {
        assert!(["", "co", "COMP"].iter().all(|q| enter_picks(q, "compact")) && enter_picks("fetch", "mcp:fetch"));
        assert!(!enter_picks("Review", "review") && !enter_picks("summary", "compact"));
    }

    #[test]
    fn a_pick_replaces_the_first_word() {
        assert_eq!(apply_command("/com", "compact"), ("/compact ".into(), 9));
        assert_eq!(apply_command("/co keep the tests", "compact"), ("/compact keep the tests".into(), 9));
        assert_eq!(apply_command("/co\nsecond line", "compact"), ("/compact \nsecond line".into(), 9));
    }
}
