//! The rail's Activity view (`ActivityPanel.tsx`): the agents this chat's agent started. Clicking one opens its
//! conversation in the chat's one agent tab.

use rune::{Cx, El, Tx, col, row};

use crate::app::App;
use crate::chat::{self, agent::{progress, state_icon}, sub_agents::sub_agents, tabs::Tab};
use crate::theme::{CAPTION, LABEL};
use crate::ui::{Ui, label};

use super::parts::empty;

/// How many of the chat's sub-agents work right now.
pub fn working(app: &App, chat: &str) -> usize {
    app.data.conversation(chat).conversation.map_or(0, |c| sub_agents(&c).iter().filter(|a| a.is_running()).count())
}

pub fn view(app: &App, cx: &Cx<App>, ui: &Ui, chat: &str) -> Vec<El> {
    let t = &ui.t;
    let loaded = app.data.conversation(chat).conversation;
    let agents = loaded.as_deref().map(sub_agents).unwrap_or_default();
    if agents.is_empty() {
        return vec![col().px(12.0).py(12.0).child(empty(t, "Sub-agents this chat starts show up here."))];
    }
    let tabs = chat::tabs_of(app, chat);
    let on_show = match tabs.active_tab() {
        Some(Tab::Agent { id, .. }) => Some(id.as_str()),
        _ => None,
    };
    let rows = agents.iter().map(|a| {
        let doing = if a.is_running() { a.current_step() } else { None };
        let about = [Some(progress(cx, a).as_str()), doing.or(a.kind)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let current = on_show == Some(a.id);
        let words = col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .child(label(a.title, LABEL, t.text).truncate())
            .child(label(about.clone(), CAPTION, t.muted).truncate());
        let (id, tab) = (chat.to_owned(), Tab::Agent { id: a.id.to_owned(), title: a.title.to_owned() });
        let r = row()
            .key(format!("agent {}", a.id))
            .role("button")
            .label(format!("{}, {about}", a.title))
            .help(a.title)
            .a11y_selected(current)
            .w_full()
            .px(18.0)
            .py(6.0)
            .gap(8.0)
            .center_y()
            .hover(t.hover)
            .focusable(true)
            .on_press(move |app: &mut App, tx: &mut Tx| chat::open_tab(app, &id, tab.clone(), tx))
            .child(state_icon(t, a.state, 16.0))
            .child(words);
        if current { r.fill(t.active) } else { r }
    });
    vec![col().role("list").label("Sub-agents").w_full().py(4.0).children(rows)]
}
