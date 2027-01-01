//! The button that opens a chat's worktree (`OpenInButton.tsx`): the app's logo opens it in the one used last,
//! the chevron lists them all.

use rune::{El, SurfaceFit, el, row};
use rune_kit::{MenuEntry, MenuItem, Placement};

use super::{OpenTarget, TargetKind, main_target, open, open_targets, scan, set_open_in_terminal, unavailable};
use crate::app::App;
use crate::icons;
use crate::theme::{CONTROL, RADIUS};
use crate::ui::{self, Ui};
use crate::wire::is_remote;

/// The app's own icon, or a stand-in for its kind.
pub fn target_icon(app: &App, ui: &Ui, target: &OpenTarget, size: f32) -> El {
    if let Some(Some(pixels)) = app.platform.open_in.icons.get(&target.id) {
        return el().size(size, size).pixels_fit(pixels, SurfaceFit::Fit);
    }
    let glyph = match target.kind {
        TargetKind::FileManager => &icons::FOLDER,
        TargetKind::Terminal => &icons::SQUARE_TERMINAL,
        TargetKind::Editor if target.in_terminal => &icons::SQUARE_TERMINAL,
        TargetKind::Editor => &icons::CODE_XML,
    };
    ui::glyph(glyph, size, ui.t.muted)
}

/// The "Open in" button of a chat whose folder is on this computer; empty for others.
pub fn open_in_button(app: &App, ui: &mut Ui, chat: &str) -> El {
    // A server's chat: the worktree is on its disk.
    let Some(session) = app.data.session(chat).filter(|_| !is_remote(chat)) else { return el() };
    let t = ui.t.clone();
    let state = &app.platform.open_in;
    let all = open_targets(app);
    let main = main_target(&all).cloned();
    let blocked = unavailable(session);
    let opening = state.opening.is_some();
    let host = all.targets.iter().find(|h| Some(&h.id) == all.terminal.as_ref()).cloned();

    let label = match (blocked, &main, &host) {
        (Some(why), ..) => why.to_owned(),
        (None, Some(m), Some(h)) if m.in_terminal => format!("Open worktree in {} in {}", m.name, h.name),
        (None, Some(m), _) => format!("Open worktree in {}", m.name),
        (None, None, _) => "Looking for editors".to_owned(),
    };
    let mark = main.as_ref().map_or_else(|| ui::glyph(&icons::CODE_XML, 16.0, t.muted), |m| target_icon(app, ui, m, 16.0));
    let mut press = ui::icon_button(&icons::CODE_XML, label).lead(mark).disabled(blocked.is_some() || main.is_none() || opening);
    if let Some(m) = &main {
        let (chat, id) = (chat.to_owned(), m.id.clone());
        press = press.on_press(move |app: &mut App, tx: &mut rune::Tx| open(app, &chat, &id, tx));
    }

    let key = format!("open-in:{}:{chat}", ui.window);
    let is_open = app.is_open(&key);
    let toggle = key.clone();
    let mut chevron = row()
        .key("open-in-menu")
        .role("button")
        .label("Open worktree in…")
        .help(blocked.unwrap_or("Open worktree in…"))
        .size(16.0, 28.0)
        .center()
        .radius(RADIUS)
        .hover_group()
        .child(ui::glyph(&icons::CHEVRON_DOWN, 12.0, if is_open { t.text } else { t.muted }).group_color(t.text));
    chevron = if blocked.is_some() || opening {
        chevron.disabled(true).opacity(0.5)
    } else {
        // Looked for again on approach, so an app installed since shows when it opens.
        chevron.focusable(true).on_hover_change(|app: &mut App, over, _| if over { scan(app) }).on_press(move |app: &mut App| {
            scan(app);
            app.platform.open_in.choosing_terminal = false;
            app.toggle_menu(&toggle);
        })
    };

    let mut menu = ui::menu(app, &key, chevron).placement(Placement::BottomEnd).min_width(208.0).label("Open worktree in").group_label("Open worktree in");
    if is_open {
        if state.entries.is_none() {
            menu = menu.custom(row().px(8.0).py(6.0).child(ui::label("Looking for apps…", CONTROL, t.muted)));
        }
        let mut last = None;
        for target in &all.targets {
            if last.is_some_and(|k| k != target.kind) {
                menu = menu.separator();
            }
            last = Some(target.kind);
            let (chat, id) = (chat.to_owned(), target.id.clone());
            let item = ui::item(&target.name, move |app, tx| open(app, &chat, &id, tx));
            menu = menu.item(item.key(format!("open-in-{}", target.id)).lead(target_icon(app, ui, target, 16.0)).radio(main.as_ref() == Some(target)));
        }
        let hosts: Vec<&OpenTarget> = all.targets.iter().filter(|h| h.runs_editors).collect();
        if !hosts.is_empty() && all.targets.iter().any(|e| e.in_terminal) {
            let entry = |h: &&OpenTarget| {
                let id = h.id.clone();
                let item = ui::item(&h.name, move |app, _| set_open_in_terminal(app, &id));
                MenuEntry::item(item.key(format!("run-in-{}", h.id)).lead(target_icon(app, ui, h, 16.0)).radio(host.as_ref() == Some(*h)))
            };
            let choice = MenuItem::new("Run terminal editors in")
                .key("run-terminal-editors-in")
                .lead(ui::glyph(&icons::SQUARE_TERMINAL, 16.0, t.muted))
                .shortcut(host.as_ref().map_or("", |h| &h.name))
                .submenu(hosts.iter().map(entry).collect(), state.choosing_terminal)
                .submenu_min_width(176.0)
                .on_submenu(|app: &mut App, open| app.platform.open_in.choosing_terminal = open);
            menu = menu.separator().item(choice);
        }
    }
    let menu = menu.build(&t.kit, &mut ui.layer);
    row().key("open-in").role("group").label("Open worktree").center_y().child(press.build(&t).key("open-in-main")).child(menu)
}
