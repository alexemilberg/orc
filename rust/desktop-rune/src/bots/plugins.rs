//! What a bot can use besides the web and its files, to add, set up and remove (`BotPlugins`).

use rune::{El, Icon, Span, TextEdit, Tx, col, row};
use serde_json::{Map, Value};

use super::details::{Details, bot_id, of};
use super::model::Plugin;
use super::{edit, fields};
use crate::api::{Api, ApiResult};
use crate::app::App;
use crate::icons;
use crate::theme::{CAPTION, CONTROL, LABEL, RADIUS_SM, Theme, weight};
use crate::ui::{self, Size, Ui, Variant};

/// Past the icon, where a plugin's words start.
const INDENT: f32 = 42.0;

#[derive(Default)]
pub struct Editing {
    /// Set while its fields are open, by field id: to add it, or to change what was filled in.
    draft: Option<Vec<(String, TextEdit)>>,
    busy: bool,
    failed: Option<String>,
}

pub fn refresh(app: &mut App) {
    let Some(bot) = bot_id(app) else { return };
    let own = bot.clone();
    app.load(format!("bot-plugins:{bot}"), 100, move |api| api.bot_plugins(&bot), move |app, res, _| {
        if let Some(d) = of(app, &own) {
            d.plugins.take(res);
        }
    });
}

fn icon_of(plugin: &str) -> &'static Icon {
    match plugin {
        "github" => &icons::CODE_XML,
        "forgejo" => &icons::GIT_BRANCH,
        "calendar" => &icons::CALENDAR_DAYS,
        "calendarlink" => &icons::CALENDAR_SEARCH,
        "email" => &icons::MAIL,
        "ssh" => &icons::SERVER,
        _ => &icons::PLUG,
    }
}

pub fn view(ui: &Ui, d: &Details) -> El {
    let t = &ui.t;
    let words = format!("What {} can use besides the web and its own files. Only this bot gets what you add here.", d.bot.name);
    let mut out = col().key("plugins").w_full().gap(12.0).child(ui::label(words, LABEL, t.muted).wrap());
    if let Some(e) = &d.plugins.error {
        out = out.child(ui::error_text(t, e));
    }
    let none = Editing::default();
    let rows = d.plugins.items.iter().flatten().map(|p| plugin(t, p, d.plugin.get(&p.id).unwrap_or(&none)));
    out.child(col().w_full().gap(16.0).children(rows))
}

fn plugin(t: &Theme, p: &Plugin, now: &Editing) -> El {
    let action = |label: &str, name: String, variant: Variant, act: fn(&mut App, &Plugin, &mut Tx)| {
        let own = p.clone();
        let disabled = now.busy && label != "Set up";
        let b = ui::button(label, variant).size(Size::Sm).disabled(disabled).on_press(move |app: &mut App, tx: &mut Tx| act(app, &own, tx));
        b.build(t).key(format!("plugin-{}-{}", label.to_lowercase().replace(' ', "-"), p.id)).label(name)
    };
    let mark = row().size(32.0, 32.0).center().radius(RADIUS_SM).fill(t.active).child(ui::glyph(icon_of(&p.id), 16.0, t.muted));
    let words = col().grow(1.0).shrink().min_w(0.0).child(ui::label(&p.name, weight(CONTROL, 500.0), t.text)).child(ui::label(&p.about, LABEL, t.muted).wrap());
    let mut head = row().w_full().gap(10.0).items_start().child(mark).child(words);
    if now.draft.is_none() {
        let mut actions = row().gap(4.0);
        if p.added {
            if !p.fields.is_empty() {
                actions = actions.child(action("Set up", format!("Set up {}", p.name), Variant::Quiet, open));
            }
            actions = actions.child(action("Remove", format!("Remove {}", p.name), Variant::Quiet, remove));
        } else {
            actions = actions.child(action("Add", format!("Add {}", p.name), Variant::Secondary, |app, p, tx| {
                if p.fields.is_empty() { save(app, p) } else { open(app, p, tx) }
            }));
        }
        head = head.child(actions);
    }
    let mut out = col().key(format!("plugin-{}", p.id)).w_full().gap(10.0).child(head);
    if let Some(problem) = &p.problem {
        let mark = row().pt(2.0).child(ui::glyph(&icons::CIRCLE_ALERT, 14.0, t.in_review));
        out = out.child(row().w_full().pl(INDENT).gap(6.0).items_start().child(mark).child(ui::label(problem, LABEL, t.muted).wrap().grow(1.0).shrink()));
    }
    if let Some(draft) = &now.draft {
        return out.child(form(t, p, draft, now));
    }
    if p.added {
        for f in &p.fields {
            if let Some(value) = p.settings.as_ref().and_then(|s| s.get(&f.id)).filter(|v| !v.is_empty()) {
                let line = format!("{}: {value}", f.label);
                let (from, to) = (f.label.len() + 2, line.len());
                out = out.child(ui::label(line, LABEL, t.muted).spans(vec![Span::new(from, to).color(t.text)]).wrap().pl(INDENT));
            }
        }
    }
    match &now.failed {
        Some(e) => out.child(ui::error_text(t, e).pl(INDENT)),
        None => out,
    }
}

fn form(t: &Theme, p: &Plugin, draft: &[(String, TextEdit)], now: &Editing) -> El {
    let mut out = col().key("form").w_full().pl(INDENT).gap(12.0);
    for (i, f) in p.fields.iter().enumerate() {
        let Some((_, text)) = draft.get(i) else { continue };
        let (own, send) = (p.id.clone(), p.clone());
        let field = fields::input(t, &format!("plugin-{}-{}", p.id, f.id), &f.label, text, |input| {
            let input = if f.secret { input.secure() } else { input };
            input
                .description(&f.help)
                .placeholder(if f.secret && p.added { "Saved. Leave empty to keep it." } else { &f.placeholder })
                .on_edit_opt(move |app: &mut App| Some(&mut app.bots.details.as_mut()?.plugin.get_mut(&own)?.draft.as_mut()?.get_mut(i)?.1))
                .on_submit(move |app: &mut App, _: &mut Tx| save(app, &send))
        });
        out = out.child(fields::labelled(t, &f.label, field).child(ui::label(&f.help, CAPTION, t.muted).wrap()));
    }
    if let Some(e) = &now.failed {
        out = out.child(ui::error_text(t, e).key("plugin-problem"));
    }
    let (own, send) = (p.id.clone(), p.clone());
    let cancel = ui::button("Cancel", Variant::Ghost).size(Size::Sm).on_press(move |app: &mut App| {
        if let Some(d) = &mut app.bots.details {
            d.plugin.remove(&own);
        }
    });
    let label = if p.added { "Save".into() } else { format!("Add {}", p.name) };
    let done = ui::button(label, Variant::Primary).size(Size::Sm).disabled(now.busy).on_press(move |app: &mut App| save(app, &send));
    out.child(row().w_full().gap(8.0).justify_end().child(cancel.build(t).key("plugin-cancel")).child(done.build(t).key("plugin-done")))
}

/// Opens its fields, with what was filled in.
fn open(app: &mut App, p: &Plugin, tx: &mut Tx) {
    let Some(d) = &mut app.bots.details else { return };
    let saved = |id: &str| p.settings.as_ref().and_then(|s| s.get(id)).map_or("", String::as_str);
    let draft = p.fields.iter().map(|f| (f.id.clone(), edit(saved(&f.id)))).collect();
    d.plugin.insert(p.id.clone(), Editing { draft: Some(draft), ..Editing::default() });
    if let Some(f) = p.fields.first() {
        tx.focus_when_shown_in_and_reveal(format!("plugin-{}-{}", p.id, f.id), "input", false);
    }
}

fn save(app: &mut App, p: &Plugin) {
    let draft = app.bots.details.as_ref().and_then(|d| d.plugin.get(&p.id)).and_then(|e| e.draft.as_ref());
    let settings: Map<String, Value> = draft.into_iter().flatten().map(|(id, e)| (id.clone(), Value::from(e.text.as_str()))).collect();
    act(app, &p.id, move |api, bot, plugin| api.put_bot_plugin(bot, plugin, &Value::Object(settings)));
}

fn remove(app: &mut App, p: &Plugin, _: &mut Tx) {
    act(app, &p.id, |api, bot, plugin| api.delete_bot_plugin(bot, plugin));
}

fn act(app: &mut App, plugin: &str, run: impl FnOnce(&Api, &str, &str) -> ApiResult<()> + Send + 'static) {
    let Some(d) = app.bots.details.as_deref_mut() else { return };
    let now = d.plugin.entry(plugin.to_owned()).or_default();
    if now.busy {
        return;
    }
    now.busy = true;
    now.failed = None;
    let (bot, plugin) = (d.bot.id.clone(), plugin.to_owned());
    let (own, own_plugin) = (bot.clone(), plugin.clone());
    app.spawn(
        move |api| run(api, &bot, &plugin),
        move |app, res, tx| {
            let Some(d) = of(app, &own) else { return };
            match res {
                Ok(()) => drop(d.plugin.remove(&own_plugin)),
                Err(e) => {
                    let now = d.plugin.entry(own_plugin).or_default();
                    now.busy = false;
                    now.failed = Some(e.message);
                    tx.scroll_into_view("plugin-problem");
                }
            }
            refresh(app);
        },
    );
}
