//! A bot's face, name, job and instructions, what it can use, what it remembers and what it may do
//! (`EditBotDialog`).

use std::collections::HashMap;

use rune::{El, TextEdit, Tx, col, el, row};
use rune_kit::Dialog;
use serde_json::json;

use super::model::{Bot, Grant, Look, MAX_INSTRUCTIONS, MAX_NAME, MAX_ROLE, Memory, Plugin};
use super::{avatar, edit, fields, grants, memory, plugins};
use crate::app::App;
use crate::theme::{CAPTION, LABEL, Theme};
use crate::ui::{self, Ui, Variant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Profile,
    Plugins,
    Memory,
    Permissions,
}

/// A list as last read; None until it is here.
pub struct Listed<T> {
    pub items: Option<Vec<T>>,
    pub error: Option<String>,
}

impl<T> Default for Listed<T> {
    fn default() -> Self {
        Self { items: None, error: None }
    }
}

impl<T> Listed<T> {
    /// A failed read keeps what was there.
    pub fn take(&mut self, res: crate::api::ApiResult<Vec<T>>) {
        match res {
            Ok(items) => *self = Self { items: Some(items), error: None },
            Err(e) => self.error = Some(e.message),
        }
    }
}

/// The open dialog. Its bot is as it was when it opened, with the fields the user has changed since.
pub struct Details {
    pub bot: Bot,
    view: View,
    look: Look,
    name: TextEdit,
    role: TextEdit,
    instructions: TextEdit,
    saving: bool,
    error: Option<String>,
    pub memories: Listed<Memory>,
    pub memory: memory::Editing,
    pub grants: Listed<Grant>,
    pub grant_failed: Option<String>,
    pub plugins: Listed<Plugin>,
    /// By plugin id.
    pub plugin: HashMap<String, plugins::Editing>,
}

pub fn open(app: &mut App, bot: &Bot, view: View) {
    app.bots.details = Some(Box::new(Details {
        bot: bot.clone(),
        view,
        look: bot.look(),
        name: edit(&bot.name),
        role: edit(&bot.role),
        instructions: edit(&bot.instructions),
        saving: false,
        error: None,
        memories: Listed::default(),
        memory: memory::Editing::default(),
        grants: Listed::default(),
        grant_failed: None,
        plugins: Listed::default(),
        plugin: HashMap::new(),
    }));
    memory::refresh(app);
    grants::refresh(app);
    plugins::refresh(app);
}

/// The open dialog, if it is still this bot's: an answer can come after it closed.
pub fn of<'a>(app: &'a mut App, bot: &str) -> Option<&'a mut Details> {
    app.bots.details.as_deref_mut().filter(|d| d.bot.id == bot)
}

/// The open dialog's bot.
pub fn bot_id(app: &App) -> Option<String> {
    app.bots.details.as_ref().map(|d| d.bot.id.clone())
}

fn close(app: &mut App, _: &mut Tx) {
    app.bots.details = None;
}

pub fn dialog(app: &App, ui: &mut Ui) {
    let Some(d) = &app.bots.details else { return };
    let t = ui.t.clone();
    let count = |n: usize| (n > 0).then_some(n);
    let added = d.plugins.items.as_ref().map_or(0, |p| p.iter().filter(|p| p.added).count());
    let tabs = [
        (View::Profile, "Profile", None),
        (View::Plugins, "Plugins", count(added)),
        (View::Memory, "Memory", count(d.memories.items.as_ref().map_or(0, Vec::len))),
        (View::Permissions, "Permissions", count(d.grants.items.as_ref().map_or(0, Vec::len))),
    ];
    let strip = tabs.into_iter().fold(row().key("bot-tabs").role("tablist").label("Bot details").w_full().h(31.0).focus_group(), |r, (view, name, count)| {
        r.child(tab(&t, name, count, d.view == view, view))
    });
    let strip = col().w_full().mt(-4.0).child(strip).child(ui::hairline(&t));
    let (body, buttons) = match d.view {
        View::Profile => profile(&t, d),
        View::Plugins => (plugins::view(ui, d), vec![]),
        View::Memory => (memory::view(&t, d), vec![]),
        View::Permissions => (grants::view(&t, d), vec![]),
    };
    // The profile has Cancel, so only the others need the ✕.
    sheet(ui, "bot-dialog", "Bot details", d.view != View::Profile, close, col().w_full().gap(16.0).child(strip).child(body), buttons);
}

/// A 448pt dialog that is as tall as what is in it and scrolls when the window is lower. `x`: with a close button.
pub fn sheet(ui: &mut Ui, key: &str, title: &str, x: bool, close: impl Fn(&mut App, &mut Tx) + 'static, body: El, buttons: Vec<El>) {
    let mut inner = col().w_full().px(16.0).pb(16.0).gap(16.0).child(body.key("content"));
    if !buttons.is_empty() {
        inner = inner.child(row().key("buttons").w_full().gap(8.0).justify_end().children(buttons));
    }
    Dialog::new(key, title).width(448.0).fit().layer_margin(32.0).close_button(x).body_scrollable(true).open(true).on_close_tx(close).child(inner).build(&ui.t.kit, &mut ui.layer);
}

fn tab(t: &Theme, name: &'static str, count: Option<usize>, on: bool, view: View) -> El {
    let mut e = row()
        .key(format!("bot-tab-{name}"))
        .role("tab")
        .label(name)
        .a11y_selected(on)
        .h_full()
        .px(12.0)
        .gap(8.0)
        .center_y()
        .focusable(true)
        .tab_index(if on { 0 } else { -1 })
        .hover_group()
        .on_press(move |app: &mut App| {
            if view == View::Permissions {
                // Removing a plugin takes its permissions along.
                grants::refresh(app);
            }
            if let Some(d) = &mut app.bots.details {
                d.view = view;
            }
        })
        .child(ui::label(name, LABEL, if on { t.text } else { t.muted }).group_color(t.text));
    if let Some(n) = count {
        e = e.child(ui::label(n.to_string(), CAPTION.mono(), t.passive));
    }
    // A hairline between tabs, and the chosen one's underline.
    e = e.child(el().pin(None, Some(0.0), Some(0.0), Some(0.0)).w(1.0).fill(t.border));
    if on { e.fill(t.active).child(el().pin(Some(0.0), None, Some(0.0), Some(0.0)).h(2.0).fill(t.brand)) } else { e.hover(t.hover) }
}

fn profile(t: &Theme, d: &Details) -> (El, Vec<El>) {
    let name = fields::input(t, "bot-name", "Name", &d.name, |i| {
        i.max_len(MAX_NAME).placeholder("What to call it").on_edit_opt(|app: &mut App| app.bots.details.as_mut().map(|d| &mut d.name)).on_submit(save)
    });
    let role = fields::input(t, "bot-role", "Job", &d.role, |i| {
        i.max_len(MAX_ROLE)
            .placeholder("What it does, in a few words")
            .on_edit_opt(|app: &mut App| app.bots.details.as_mut().map(|d| &mut d.role))
            .on_submit(save)
    });
    let how = fields::area(t, "bot-instructions", "Instructions", 7, &d.instructions, |a| {
        a.max_len(MAX_INSTRUCTIONS)
            .placeholder("How it should work: what to look at, what to leave out, how to answer.")
            .on_edit_opt(|app: &mut App| app.bots.details.as_mut().map(|d| &mut d.instructions))
    });
    let look = fields::look_picker(t, "bot", d.look, |app| app.bots.details.as_mut().map(|d| &mut d.look));
    let mut body = col()
        .key("profile")
        .w_full()
        .gap(16.0)
        .child(col().w_full().items_center().gap(12.0).child(avatar::lively(t, d.look, 72.0)).child(look))
        .child(fields::labelled(t, "Name", name))
        .child(fields::labelled(t, "Job", role))
        .child(fields::labelled(t, "Instructions", how));
    if let Some(e) = &d.error {
        body = body.child(ui::error_text(t, e));
    }
    let named = !d.name.text.trim().is_empty();
    let mut save = ui::button(if d.saving { "Saving…" } else { "Save" }, Variant::Primary).disabled(!named || d.saving).on_press(save);
    if !named {
        save = save.help("The bot needs a name");
    }
    (body, vec![ui::button("Cancel", Variant::Ghost).on_press(close).build(t).key("bot-cancel"), save.build(t).key("bot-save")])
}

fn save(app: &mut App, _: &mut Tx) {
    let Some(d) = app.bots.details.as_deref_mut().filter(|d| !d.saving && !d.name.text.trim().is_empty()) else { return };
    d.saving = true;
    d.error = None;
    let changes = json!({ "name": d.name.text.trim(), "role": d.role.text.trim(), "instructions": d.instructions.text.trim(), "color": d.look.color, "shape": d.look.shape });
    let (ask, own) = (d.bot.id.clone(), d.bot.id.clone());
    app.spawn(
        move |api| api.update_bot(&ask, &changes),
        move |app, res, tx| {
            let Some(d) = of(app, &own) else { return };
            d.saving = false;
            match res {
                Ok(()) => close(app, tx),
                Err(e) => d.error = Some(e.message),
            }
        },
    );
}
