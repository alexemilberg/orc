//! The rail's pull requests (`PullRequests.tsx`) and the icons that stand for one. The daemon attaches those opened
//! from the chat's branch when it is asked to refresh; others are attached here by link or number. What it knew
//! comes first, then what the hosts say now.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rune::{El, TextEdit, Tx, col, el, row};
use rune_kit::TextInput;

use crate::api::{Api, ApiResult};
use crate::app::App;
use crate::icons;
use crate::theme::{CAPTION, LABEL, RADIUS, Theme};
use crate::ui::{self, Size, Ui, Variant, glyph, label, loading};

use super::box_tabs::shows_pulls;
use super::parts::{change_counts, empty, rail_problem};
use super::pull_words::{pull_error, pull_facts, pull_glyph, pull_names, pull_tone};
use super::rail::{section_with, shown_view, state, wide};
use super::rail_prefs::{Rail, Section, View};
use super::set_rail;
use super::workspace::{Pull, Pulls};

/// The hosts are asked at most this often, and again after this long while the rail shows.
const REFRESH_GAP_MS: u64 = 15_000;
const POLL_MS: u64 = 60_000;

#[derive(Default)]
pub struct Read {
    data: Option<Pulls>,
    // Kept apart, so that reading what is stored does not clear what the hosts or a detach answered.
    stored_error: Option<String>,
    hosts_error: Option<String>,
    detach_error: Option<(String, String)>,
    refreshed: bool,
    detaching: bool,
    attach: Option<Attach>,
    /// Counts attaches and detaches: a refresh that began before one would bring back the old list.
    changes: Arc<AtomicU64>,
    polling: bool,
}

#[derive(Default)]
struct Attach {
    link: TextEdit,
    busy: bool,
    error: Option<String>,
}

/// The rail shows a chat's pull requests, or its agent may have opened or pushed to one.
pub fn shown(app: &mut App, chat: &str) {
    reload(app, chat);
    refresh(app, chat);
    poll(app, chat);
}

/// Asks the hosts again every minute for as long as the rail shows them.
fn poll(app: &mut App, chat: &str) {
    if std::mem::replace(&mut state(app, chat).pulls.polling, true) {
        return;
    }
    let id = chat.to_owned();
    app.after(POLL_MS, move |app, tx| {
        state(app, &id).pulls.polling = false;
        if app.shown_chats().contains(&id) && (shown_view(app, &id) == Some(View::Changes) || shows_pulls(app, &id)) {
            if tx.window_visible() {
                refresh(app, &id);
            }
            poll(app, &id);
        }
    });
}

/// What is stored is cheap to read after each of the agent's steps: it can attach and detach too.
fn reload(app: &mut App, chat: &str) {
    load(app, chat, false);
}

pub fn refresh(app: &mut App, chat: &str) {
    load(app, chat, true);
}

fn load(app: &mut App, chat: &str, hosts: bool) {
    let changes = state(app, chat).pulls.changes.clone();
    let (id, own) = (chat.to_owned(), chat.to_owned());
    let (key, gap) = if hosts { ("pr-hosts", REFRESH_GAP_MS) } else { ("pr", 1000) };
    app.load(
        format!("{key}:{chat}"),
        gap,
        move |api| (changes.load(Ordering::Relaxed), api.pulls(&id, hosts)),
        move |app, (before, res), _| {
            let read = &mut state(app, &own).pulls;
            read.refreshed |= hosts;
            if read.changes.load(Ordering::Relaxed) != before {
                return;
            }
            match res {
                Ok(mut pulls) => {
                    // What is stored says nothing about the hosts: a problem with them stays shown.
                    if hosts {
                        read.hosts_error = None;
                    } else {
                        pulls.problem = read.data.take().and_then(|d| d.problem);
                    }
                    (read.data, read.stored_error) = (Some(pulls), None);
                }
                Err(e) if hosts => read.hosts_error = Some(pull_error(&e)),
                Err(e) => read.stored_error = Some(pull_error(&e)),
            }
        },
    );
}

/// Runs an attach or detach; `done` hears why it failed, if it did.
fn change(app: &App, chat: &str, call: impl FnOnce(&Api) -> ApiResult<Pulls> + Send + 'static, done: impl FnOnce(&mut Read, Option<String>) + Send + 'static) {
    let id = chat.to_owned();
    app.spawn(call, move |app, res, _| {
        let read = &mut state(app, &id).pulls;
        match res {
            Ok(mut pulls) => {
                read.changes.fetch_add(1, Ordering::Relaxed);
                pulls.problem = read.data.take().and_then(|d| d.problem);
                read.data = Some(pulls);
                done(read, None);
                // A refresh this overtook was dropped, but the daemon stored what it found.
                reload(app, &id);
            }
            Err(e) => done(read, Some(pull_error(&e))),
        }
    });
}

fn detach(app: &mut App, chat: &str, url: &str) {
    let read = &mut state(app, chat).pulls;
    (read.detaching, read.detach_error) = (true, None);
    let (id, link, own) = (chat.to_owned(), url.to_owned(), url.to_owned());
    change(app, chat, move |api| api.detach_pull(&id, &link), move |read, failed| {
        read.detaching = false;
        read.detach_error = failed.map(|e| (own, e));
    });
}

fn attach(app: &mut App, chat: &str) {
    let Some(form) = state(app, chat).pulls.attach.as_mut() else { return };
    let link = form.link.text.trim().to_owned();
    if form.busy || link.is_empty() {
        return;
    }
    form.busy = true;
    let id = chat.to_owned();
    change(app, chat, move |api| api.attach_pull(&id, &link), |read, failed| match (failed, &mut read.attach) {
        (Some(error), Some(form)) => (form.busy, form.error) = (false, Some(error)),
        _ => read.attach = None,
    });
}

pub fn view(app: &App, t: &Theme, chat: &str, rail: &Rail) -> El {
    let read = app.inspector.chats.get(chat).map(|c| &c.pulls);
    let prs = read.and_then(|r| r.data.as_ref()).map_or(&[][..], |d| &d.prs);
    let open = rail.shows(Section::Pulls);
    let attaching = open && read.is_some_and(|r| r.attach.is_some());
    let add = read.is_some_and(|r| r.data.is_some()).then(|| {
        let id = chat.to_owned();
        ui::icon_button(&icons::PLUS, "Attach pull request")
            .size(Size::Xs)
            .on_press(move |app: &mut App, tx: &mut Tx| {
                state(app, &id).pulls.attach = (!attaching).then(Attach::default);
                if !attaching {
                    set_rail(app, &id, |r| {
                        if !r.shows(Section::Pulls) {
                            r.toggle(Section::Pulls);
                        }
                    });
                    tx.focus_when_shown("attach-pull", false);
                }
            })
            .build(t)
            .key("attach")
            .expanded(attaching)
    });
    let count = (!prs.is_empty()).then(|| prs.len().to_string());
    let id = chat.to_owned();
    let toggle = move |app: &mut App, _: &mut Tx| set_rail(app, &id, |r| r.toggle(Section::Pulls));
    let body = || read.and_then(|r| r.attach.as_ref()).map(|form| attach_form(t, chat, form)).into_iter().chain(list(app, t, chat)).collect();
    section_with(t, "Pull requests", count.as_deref(), add, open, toggle, if open { body() } else { Vec::new() })
}

/// The chat's pull requests, or why there are none to show.
pub fn list(app: &App, t: &Theme, chat: &str) -> Vec<El> {
    let Some(read) = app.inspector.chats.get(chat).map(|c| &c.pulls) else { return vec![loading(t, "Looking for pull requests").px(6.0)] };
    let prs = read.data.as_ref().map_or(&[][..], |d| &d.prs);
    let mut body = Vec::new();
    let detach_error = read.detach_error.as_ref().filter(|(url, _)| prs.iter().any(|p| p.url == *url)).map(|(_, e)| e);
    let hosts = || read.data.as_ref()?.problem.as_ref().map(|p| &p.message);
    let problem = detach_error.or(read.hosts_error.as_ref()).or(read.stored_error.as_ref()).or_else(hosts);
    if !prs.is_empty() {
        body.push(wide(prs.iter().zip(pull_names(prs)).map(|(pr, name)| pull(t, chat, pr, &name, read.detaching))));
    } else if problem.is_none() {
        body.push(if read.refreshed {
            empty(t, "None yet. One opened from this chat's branch shows up here.")
        } else {
            loading(t, "Looking for pull requests").role("status").px(6.0)
        });
    }
    body.extend(problem.map(|p| rail_problem(t, p).px(6.0).py(4.0)));
    body
}

/// Opens the pull request in the browser; detaching is beside the link, not in it.
fn pull(t: &Theme, chat: &str, pr: &Pull, name: &str, detaching: bool) -> El {
    let author = if pr.author.is_empty() { "a deleted account" } else { &pr.author };
    let mut help = vec![pr.title.clone(), format!("{}#{} by {author}", pr.repo, pr.number), format!("{} → {}", pr.source_branch, pr.target_branch)];
    help.extend(pr.failed_checks().map(|c| format!("Failed: {c}")));
    let facts = pull_facts(pr).into_iter().map(|(fact, tone)| label(fact, CAPTION, tone.color(t)));
    let words = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        // Room for the detach button, which must not move the title.
        .child(label(&pr.title, LABEL, t.text).truncate().w_full().pr(24.0))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_start()
                .child(row().flex_wrap().grow(1.0).shrink().gaps(0.0, 8.0).child(label(name, CAPTION.mono(), t.muted)).children(facts))
                .children(change_counts(t, pr.additions, pr.deletions)),
        );
    let url = pr.url.clone();
    let link = row()
        .key("link")
        .role("link")
        .label(pr.title.clone())
        .help(help.join("\n"))
        .w_full()
        .px(18.0)
        .py(4.0)
        .gap(8.0)
        .items_start()
        .hover(t.hover)
        .focusable(true)
        .on_press(move |_: &mut App, tx: &mut Tx| drop(tx.open_url(&url)))
        .child(row().pt(1.0).child(glyph(pull_glyph(&pr.state), 14.0, pull_tone(pr).color(t))))
        .child(words);
    let (id, url) = (chat.to_owned(), pr.url.clone());
    let button = ui::icon_button(&icons::X, format!("Detach {name}"))
        .help("Detach from this chat")
        .size(Size::Xs)
        .disabled(detaching)
        .on_press(move |app: &mut App| detach(app, &id, &url))
        .build(t)
        .key("detach");
    el().key(format!("pull {}", pr.url)).w_full().hover_group().child(link).child(row().pin(None, Some(4.0), Some(16.0), None).group_opacity(0.0, 1.0).child(button))
}

fn attach_form(t: &Theme, chat: &str, form: &Attach) -> El {
    let mut kit = t.kit.clone();
    kit.c.text_faint = t.muted;
    let id = [(); 5].map(|()| chat.to_owned());
    let [edit, changed, submit, press, close] = id;
    let input = TextInput::new(&form.link)
        .plain()
        .text_style(LABEL)
        .height(32.0)
        .width(None)
        .label("Pull request link or number")
        .placeholder("Link or #number")
        .invalid(form.error.is_some())
        .on_edit_opt(move |app: &mut App| state(app, &edit).pulls.attach.as_mut().map(|f| &mut f.link))
        .on_change(move |app: &mut App, _: &mut Tx| {
            if let Some(f) = &mut state(app, &changed).pulls.attach {
                f.error = None;
            }
        })
        .on_submit(move |app: &mut App, _: &mut Tx| attach(app, &submit))
        .build(&kit)
        .key("attach-pull");
    let send = ui::button(if form.busy { "Attaching" } else { "Attach" }, Variant::Secondary)
        .size(Size::Sm)
        .disabled(form.busy || form.link.text.trim().is_empty())
        .on_press(move |app: &mut App| attach(app, &press))
        .build(t);
    let escape = close.clone();
    let cancel = ui::icon_button(&icons::X, "Cancel").size(Size::Xs).on_press(move |app: &mut App| state(app, &close).pulls.attach = None).build(t);
    let fill = if form.link.focused { t.hover } else { t.input.alpha(t.input.a * 0.5) };
    col()
        .key("attach-form")
        .w_full()
        .px(6.0)
        .pb(4.0)
        .gap(4.0)
        .on_escape(move |app: &mut App, _: &mut Tx| state(app, &escape).pulls.attach = None)
        .child(row().w_full().gap(6.0).center_y().child(row().grow(1.0).shrink().min_w(0.0).radius(RADIUS).fill(fill).child(input)).child(send).child(cancel))
        .children(form.error.as_ref().map(|e| ui::error_text(t, e)))
}

/// A pull request's state as a glyph; colour it with `.color(..)`.
pub fn pull_icon(ui: &Ui, state: &str, size: f32) -> El {
    glyph(pull_glyph(state), size, ui.t.muted)
}

