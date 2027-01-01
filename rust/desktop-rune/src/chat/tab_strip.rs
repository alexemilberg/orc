//! The tabs over a chat (`ui/tab.tsx`): as tall as the bar, square and flat, with a hairline between them.

use rune::{Cx, El, KeyEvent, Tx, el, row};

use super::tabs::{ChatTabs, Tab};
use crate::app::App;
use crate::icons;
use crate::sidebar;
use crate::theme::{CAPTION, LABEL, RADIUS_SM, Theme};
use crate::ui::{self, Ui, glyph, label};
use crate::wire::SessionView;

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub fn view(app: &App, _cx: &mut Cx<App>, ui: &mut Ui, s: &SessionView, tabs: &ChatTabs) -> El {
    let t = ui.t.clone();
    let title = s.title();
    let help: Vec<&str> = ["Chat", &title, s.branch.as_deref().unwrap_or_default(), s.status_text()].into_iter().filter(|p| !p.is_empty()).collect();
    let id = s.id.clone();
    let chat = tab(&t, tabs.active.is_none(), &help.join(" · "))
        .key("tab-chat")
        .pr(12.0)
        .min_w(112.0)
        .shrink()
        .on_press(move |app: &mut App| super::select_tab(app, &id, None))
        .child(ui::session_glyph(&t, s, None))
        .child(name(&t, "Chat", tabs.active.is_none()))
        .child(label(&title, CAPTION, t.muted).truncate().shrink().min_w(0.0));
    let chat = sidebar::chat_menu(app, ui, s, chat);
    row()
        .key("chat-tabs")
        .role("tablist")
        .label("Chat tabs")
        .h_full()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .scroll_x()
        .scroll_x_wheel(true)
        .focus_group()
        .focus_follows()
        // Opaque, so the other tabs scroll under it.
        .child(row().h_full().fill(t.background).sticky_left(0.0).child(chat))
        .children(tabs.tabs.iter().map(|x| other(&t, &s.id, x, tabs.active.as_ref() == Some(&x.key()))))
}

fn name(t: &Theme, s: &str, active: bool) -> El {
    label(s, LABEL, if active { t.text } else { t.muted }).group_color(t.text)
}

/// A tab's look; the caller adds what it says and does.
fn tab(t: &Theme, active: bool, help: &str) -> El {
    let tab = row()
        .role("tab")
        .label(help.to_owned())
        .help(help.to_owned())
        .a11y_selected(active)
        .focus_selected(active)
        .focusable(true)
        .hover_group()
        .h_full()
        .max_w(240.0)
        .gap(8.0)
        .pl(12.0)
        .center_y()
        .border_sides([0.0, 1.0, 0.0, 0.0], t.border);
    // Always there, so that selecting a tab does not move what it holds along by one: Rune would fade the icon into the line.
    let line = el().key("line").pin(Some(0.0), None, Some(0.0), Some(0.0)).h(2.0);
    if active { tab.fill(t.active).child(line.fill(t.brand)) } else { tab.hover(t.hover).child(line) }
}

fn other(t: &Theme, chat: &str, x: &Tab, active: bool) -> El {
    let (icon, kind, about, help) = match x {
        Tab::Diff { display, .. } => {
            (&icons::FILE_DIFF, "Diff", label(file_name(display), CAPTION.mono(), t.muted), format!("Diff · {display} · {}", x.scope().unwrap_or_default()))
        }
        Tab::File { display, .. } => (&icons::FILE_TEXT, "File", label(file_name(display), CAPTION.mono(), t.muted), format!("File · {display}")),
        Tab::Commit { sha, subject } => {
            (&icons::GIT_COMMIT_HORIZONTAL, "Commit", label(subject, CAPTION, t.muted), format!("Commit · {} · {subject}", sha.get(..7).unwrap_or(sha)))
        }
        Tab::Agent { title, .. } => (&icons::BOT, "Agent", label(title, CAPTION, t.muted), format!("Sub-agent · {title}")),
    };
    let closer = || {
        let (chat, key) = (chat.to_owned(), x.key());
        move |app: &mut App, _: &mut Tx| super::close_tab(app, &chat, &key)
    };
    let (select, own, on_delete) = (chat.to_owned(), x.key(), closer());
    let close = format!("Close {}", if kind == "Agent" { "sub-agent".into() } else { kind.to_lowercase() });
    let shut = el()
        .key("close")
        .role("button")
        .label(close.clone())
        .help(close)
        .size(20.0, 20.0)
        .center()
        .radius(RADIUS_SM)
        .hover(t.hover)
        .press_fill(t.active)
        .on_press(closer())
        .child(glyph(&icons::X, 12.0, t.muted));
    let shut = if active { shut } else { shut.group_opacity(0.0, 1.0) };
    tab(t, active, &help)
        .key(format!("tab-{kind}"))
        .pr(6.0)
        .on_press(move |app: &mut App| super::select_tab(app, &select, Some(&own)))
        .on_middle_press(closer())
        .on_key(move |app: &mut App, k: &KeyEvent, tx: &mut Tx| {
            let delete = k.key == rune::Key::Delete;
            if delete {
                on_delete(app, tx);
            }
            delete
        })
        .child(glyph(icon, 14.0, if active { t.text } else { t.muted }).group_color(t.text))
        .child(name(t, kind, active))
        .child(about.truncate().shrink().min_w(0.0))
        .child(shut)
}
