//! What a bot remembers, to read, correct, add to and remove (`BotMemory`). Each change is saved at once.

use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, row};

use super::details::{Details, bot_id, of};
use super::model::{MAX_MEMORY, Memory};
use super::{edit, fields};
use crate::api::{Api, ApiResult};
use crate::app::App;
use crate::icons;
use crate::theme::{CONTROL, LABEL, RADIUS_SM, Theme};
use crate::ui::{self, Size, Variant};
use crate::ui::Scrolls as _;

#[derive(Default)]
pub struct Editing {
    adding: TextEdit,
    /// The memory whose text is open to change.
    open: Option<(i64, TextEdit)>,
    busy: bool,
    failed: Option<String>,
}

pub fn refresh(app: &mut App) {
    let Some(bot) = bot_id(app) else { return };
    let own = bot.clone();
    app.load(format!("bot-memories:{bot}"), 100, move |api| api.bot_memories(&bot), move |app, res, _| {
        if let Some(d) = of(app, &own) {
            d.memories.take(res);
        }
    });
}

/// Makes one change, then reads them all again. `done` runs when it worked.
fn act(app: &mut App, run: impl FnOnce(&Api, &str) -> ApiResult<()> + Send + 'static, done: fn(&mut Editing)) {
    let Some(d) = app.bots.details.as_deref_mut().filter(|d| !d.memory.busy) else { return };
    d.memory.busy = true;
    d.memory.failed = None;
    let (ask, own) = (d.bot.id.clone(), d.bot.id.clone());
    app.spawn(
        move |api| run(api, &ask),
        move |app, res, _| {
            let Some(d) = of(app, &own) else { return };
            d.memory.busy = false;
            match res {
                Ok(()) => done(&mut d.memory),
                Err(e) => d.memory.failed = Some(e.message),
            }
            refresh(app);
        },
    );
}

fn add(app: &mut App, _: &mut Tx) {
    let text = app.bots.details.as_ref().map(|d| d.memory.adding.text.trim().to_owned()).unwrap_or_default();
    if !text.is_empty() {
        act(app, move |api, bot| api.add_bot_memory(bot, &text), |m| m.adding = edit(""));
    }
}

fn save(app: &mut App, _: &mut Tx) {
    let Some(d) = app.bots.details.as_deref_mut() else { return };
    let Some((id, text)) = d.memory.open.as_ref().map(|(id, e)| (*id, e.text.trim().to_owned())) else { return };
    if text.is_empty() {
        return;
    }
    if d.memories.items.iter().flatten().any(|m| m.id == id && m.text == text) {
        d.memory.open = None;
        return;
    }
    act(app, move |api, bot| api.update_bot_memory(bot, id, &text), |m| m.open = None);
}

pub fn view(t: &Theme, d: &Details) -> El {
    let m = &d.memory;
    let field = fields::input(t, "memory-add", "Something to remember", &m.adding, |i| {
        i.max_len(MAX_MEMORY)
            .placeholder("Something to remember")
            .on_edit_opt(|app: &mut App| app.bots.details.as_mut().map(|d| &mut d.memory.adding))
            .on_submit(add)
    });
    let empty = m.adding.text.trim().is_empty();
    let mut out = col()
        .key("memory")
        .w_full()
        .gap(12.0)
        .child(ui::label(format!("{} keeps what matters for later here, and knows it in every conversation and task.", d.bot.name), LABEL, t.muted).wrap())
        .child(with_button(field, ui::button("Add", Variant::Secondary).disabled(empty || m.busy).on_press(add).build(t).key("memory-add-button")));
    if let Some(e) = m.failed.as_ref().or(d.memories.error.as_ref()) {
        out = out.child(ui::error_text(t, e));
    }
    match d.memories.items.as_deref() {
        None => out,
        Some([]) => out.child(ui::label("Nothing yet.", LABEL, t.passive)),
        Some(all) => {
            let rows = all.iter().map(|memory| match &m.open {
                Some((id, text)) if *id == memory.id => editor(t, text, m.busy),
                _ => line(t, memory, m.busy),
            });
            out.child(col().key("memories").mx(-6.0).self_stretch().max_h(320.0).scroll(ScrollSpec { stick_bottom: false }).children(rows).bar(t))
        }
    }
}

fn with_button(field: El, button: El) -> El {
    row().w_full().gap(8.0).center_y().child(row().grow(1.0).shrink().min_w(0.0).child(field)).child(button)
}

fn editor(t: &Theme, text: &TextEdit, busy: bool) -> El {
    let field = fields::input(t, "memory-edit", "Memory", text, |i| {
        i.max_len(MAX_MEMORY)
            .on_edit_opt(|app: &mut App| Some(&mut app.bots.details.as_mut()?.memory.open.as_mut()?.1))
            .on_submit(save)
            // Leaves the row, not the dialog.
            .on_key_preview(|app: &mut App, e: &KeyEvent, _: &mut Tx| {
                let leaves = e.key == Key::Escape;
                if leaves && let Some(d) = &mut app.bots.details {
                    d.memory.open = None;
                }
                leaves
            })
    });
    let save = ui::button("Save", Variant::Secondary).disabled(text.text.trim().is_empty() || busy).on_press(save);
    with_button(field, save.build(t).key("memory-save")).px(6.0).py(4.0)
}

fn line(t: &Theme, m: &Memory, busy: bool) -> El {
    let (id, text) = (m.id, m.text.clone());
    let change = ui::icon_button(&icons::PENCIL, format!("Edit: {}", m.text)).help("Edit").size(Size::Xs).on_press(move |app: &mut App, tx: &mut Tx| {
        if let Some(d) = &mut app.bots.details {
            d.memory.open = Some((id, edit(&text)));
        }
        tx.focus_when_shown_in("memory-edit", "input", false);
    });
    let forget = ui::icon_button(&icons::TRASH_2, format!("Forget: {}", m.text))
        .help("Forget")
        .size(Size::Xs)
        .disabled(busy)
        .on_press(move |app: &mut App| act(app, move |api, bot| api.delete_bot_memory(bot, id), |_| {}));
    let actions = row().group_opacity(0.0, 1.0).group_focus_within(format!("memory-{id}")).child(change.build(t).key(format!("memory-edit-{id}"))).child(forget.build(t).key(format!("memory-forget-{id}")));
    row()
        .key(format!("memory-{id}"))
        .w_full()
        .gap(4.0)
        .py(4.0)
        .pr(4.0)
        .pl(6.0)
        .items_start()
        .radius(RADIUS_SM)
        .hover(t.hover)
        .hover_group()
        .child(ui::label(&m.text, CONTROL, t.text).wrap().grow(1.0).shrink().py(2.0))
        .child(actions)
}
