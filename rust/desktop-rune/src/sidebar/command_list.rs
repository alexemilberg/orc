//! A search field over a list the keyboard drives, on glass over the app (`CommandList.tsx`):
//! the command palette, and any other quick picker.

use std::rc::Rc;

use rune::{Color, El, Icon, Key, KeyEvent, ScrollSpec, Shadow, TextEdit, Transition, Tx, col, el, row};
use rune_kit::TextInput;

use super::search::keep_active;
use crate::app::App;
use crate::icons;
use crate::theme::{CAPTION, CONTROL, LABEL, RADIUS_PANEL, SUBTITLE, Theme, weight};
use crate::ui::{self, Ui};
use crate::wire::SessionView;
use crate::ui::Scrolls as _;

const WIDTH: f32 = 720.0;
const LIST: f32 = 420.0;

pub type Run = Rc<dyn Fn(&mut App, &mut Tx)>;

pub struct Item {
    /// Stable across refreshes, so the highlighted row stays put.
    pub id: String,
    pub label: String,
    pub icon: Option<&'static Icon>,
    /// A chat: its status glyph leads the row.
    pub chat: Option<SessionView>,
    /// Muted, at the row's end: a chat's project and state, a project's folder.
    pub hint: Option<String>,
    pub shortcut: Option<&'static str>,
    /// A group heading over the row.
    pub heading: Option<&'static str>,
    pub run: Run,
}

/// What the user typed and the row they moved to. Reset it on opening.
#[derive(Default)]
pub struct Typed {
    pub query: TextEdit,
    active: Option<String>,
}

pub struct CommandList {
    /// Unique among dialogs.
    pub key: &'static str,
    /// Names the dialog and its list for screen readers.
    pub name: &'static str,
    pub label: &'static str,
    pub placeholder: &'static str,
    /// Already filtered by the query.
    pub items: Vec<Item>,
    pub empty: &'static str,
    pub footer: Option<El>,
    pub typed: fn(&mut App) -> &mut Typed,
    pub close: fn(&mut App),
}

impl CommandList {
    /// Draws it over the window; call it only while it is open. It opens and closes at once.
    pub fn show(self, typed: &Typed, ui: &mut Ui) {
        let t = ui.t.clone();
        let (key, lens, close) = (self.key, self.typed, self.close);
        let items = Rc::new(self.items);
        let active = keep_active(items.iter().map(|i| i.id.as_str()), typed.active.as_deref()).map(str::to_owned);
        let list_key = format!("{key}-list");

        let mut list = col()
            .key(list_key.clone())
            .role("listbox")
            .label(self.label)
            .w_full()
            .shrink()
            .max_h(LIST.min(ui.size.1 * 0.5))
            .padding(6.0)
            .scroll(ScrollSpec { stick_bottom: false });
        for item in items.iter() {
            if let Some(h) = item.heading {
                list = list.child(row().key(format!("heading/{h}")).px(8.0).pt(8.0).pb(4.0).child(ui::label(h, CAPTION, t.muted)));
            }
            list = list.child(line(&t, key, item, active.as_deref() == Some(&item.id), lens, close));
        }
        if items.is_empty() {
            list = list.child(ui::label(self.empty, LABEL, t.muted).px(8.0).py(12.0));
        }

        let (keyed, chosen) = (items.clone(), active.clone());
        let field = TextInput::new(&typed.query)
            .plain()
            .text_style(weight(SUBTITLE, 400.0))
            .height(48.0)
            .width(None)
            .label(self.placeholder)
            .placeholder(self.placeholder)
            .on_edit(move |app: &mut App| &mut lens(app).query)
            .on_change(move |app: &mut App, tx: &mut Tx| {
                lens(app).active = None;
                tx.scroll_into_view_in(list_key.clone(), format!("{key}-top"));
            })
            .on_key_preview(move |app: &mut App, ev: &KeyEvent, tx: &mut Tx| on_key(app, ev, tx, key, &keyed, chosen.as_deref(), lens, close))
            .active_descendant(active.as_ref().map(|id| row_key(key, id)))
            .build(&t.kit);
        let head = row()
            .w_full()
            .gap(2.0)
            .px(16.0)
            .center_y()
            .child(ui::glyph(&icons::SEARCH, 16.0, t.muted))
            .child(row().grow(1.0).shrink().child(field.key(format!("{key}-input"))));

        let width = WIDTH.min(ui.size.0 - 32.0);
        let mut panel = col()
            .key(key)
            .role("dialog")
            .label(self.name)
            .w(width)
            .absolute(((ui.size.0 - width) / 2.0).round(), (ui.size.1 * 0.14).round())
            .radius(RADIUS_PANEL)
            .fill(t.popover.alpha(if t.dark { 0.6 } else { 0.68 }))
            .backdrop_blur(28.0)
            .border(1.0, t.text.alpha(0.02))
            .box_shadow(Shadow { x: 0.0, y: 4.0, blur: 12.0, spread: -4.0, color: Color::BLACK.alpha(0.14), inset: false })
            .transition(Transition::none())
            .modal_tx(true, move |app: &mut App, _| close(app))
            .child(head)
            .child(ui::hairline(&t))
            .child(list.bar(&t));
        if let Some(f) = self.footer {
            panel = panel.child(ui::hairline(&t)).child(row().w_full().px(16.0).py(6.0).gap(12.0).center_y().child(f));
        }
        ui.layer.push(el().key(format!("{key}-scrim")).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).fill(t.scrim).transition(Transition::none()));
        ui.layer.push(panel);
    }
}

fn row_key(list: &str, id: &str) -> String {
    format!("{list}/{id}")
}

type Lens = fn(&mut App) -> &mut Typed;

#[expect(clippy::too_many_arguments, reason = "all of the list's state")]
fn on_key(app: &mut App, ev: &KeyEvent, tx: &mut Tx, key: &str, items: &[Item], active: Option<&str>, lens: Lens, close: fn(&mut App)) -> bool {
    let Some(at) = items.iter().position(|i| Some(i.id.as_str()) == active) else { return false };
    let to = match ev.key {
        Key::Down => (at + 1) % items.len(),
        Key::Up => (at + items.len() - 1) % items.len(),
        Key::Home if ev.mods.cmd => 0,
        Key::End if ev.mods.cmd => items.len() - 1,
        Key::Enter => {
            close(app);
            (items[at].run)(app, tx);
            return true;
        }
        _ => return false,
    };
    lens(app).active = Some(items[to].id.clone());
    tx.scroll_into_view_in(format!("{key}-list"), row_key(key, &items[to].id));
    true
}

fn line(t: &Theme, key: &str, item: &Item, active: bool, lens: Lens, close: fn(&mut App)) -> El {
    let (id, run) = (item.id.clone(), item.run.clone());
    let lead = match (&item.chat, item.icon) {
        (Some(s), _) => Some(ui::session_glyph(t, s, None)),
        (None, icon) => icon.map(|i| ui::glyph(i, 14.0, t.muted)),
    };
    let mut e = row()
        .key(row_key(key, &item.id))
        .role("option")
        .label(item.label.clone())
        .a11y_selected(active)
        .w_full()
        .h(32.0)
        .gap(10.0)
        .center_y()
        .pl(14.0)
        .pr(8.0)
        .radius(6.0)
        .child(row().w(14.0).center().children(lead))
        .child(ui::label(&item.label, CONTROL, t.text).truncate().grow(1.0).shrink())
        .children(item.hint.as_ref().map(|h| ui::label(h, CAPTION, t.muted).truncate().max_w(WIDTH * 0.45)))
        .children(item.shortcut.map(|s| ui::label(s, CAPTION, t.muted)))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            close(app);
            run(app, tx);
        });
    if active {
        e = e.fill(t.text.alpha(if t.dark { 0.1 } else { 0.09 }));
    } else {
        // Only a pointer that moves takes the highlight, not a list scrolling under it.
        e = e.on_pointer_move(move |app: &mut App, _| lens(app).active = Some(id.clone()));
    }
    e
}
