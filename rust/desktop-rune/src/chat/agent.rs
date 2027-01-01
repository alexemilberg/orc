//! A sub-agent's conversation in a tab of the chat (`AgentView.tsx`): what the chat's agent told it, its work and its
//! answer, drawn as the chat itself is. There is nothing to write in: only the chat's agent talks to it.

use rune::{Cx, El, col, el, row};

use super::rows::{Look, Rows};
use super::sub_agents::{State, SubAgent, sub_agents};
use super::transcript;
use crate::app::App;
use crate::icons;
use crate::inspector::time;
use crate::theme::{LABEL, Theme};
use crate::ui::{self, Ui, glyph, hairline, label, spinner};

pub fn state_icon(t: &Theme, state: State, size: f32) -> El {
    match state {
        State::Running => spinner(t, size, t.working),
        State::Completed => glyph(&icons::CIRCLE_CHECK, size, t.muted),
        State::Failed => glyph(&icons::CIRCLE_ALERT, size, t.danger),
        State::Stopped => glyph(&icons::CIRCLE_SLASH, size, t.muted),
    }
}

/// How an agent is doing. While it works, the view is drawn again each second.
pub fn progress(cx: &Cx<App>, agent: &SubAgent) -> String {
    let now = time::now_ms();
    if agent.is_running() {
        cx.wake_at_unix(now + 1000);
    }
    agent.progress(now)
}

pub fn view(app: &App, cx: &Cx<App>, ui: &Ui, chat: &str, id: &str) -> El {
    let Some(c) = app.data.conversation(chat).conversation else { return el() };
    let agents = sub_agents(&c);
    let Some(agent) = agents.iter().find(|a| a.id == id) else { return el() };
    let t = &ui.t;
    let about: Vec<&str> = agent.kind.into_iter().chain(agent.model).collect();
    let owner = Rows::new(app, ui, chat, Look::Chat).agent;
    let bar = row()
        .w_full()
        .h(31.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .child(state_icon(t, agent.state, 14.0))
        .child(label(progress(cx, agent), LABEL, t.muted).nowrap())
        .child(label(about.join(" · "), LABEL, t.passive).truncate().shrink().min_w(0.0))
        .child(ui::space())
        .child(label(format!("Started by {owner}, and reports back to it"), LABEL, t.passive).truncate().shrink().min_w(0.0));
    col().w_full().h_full().child(bar).child(hairline(t)).child(transcript::agent_view(app, ui, chat, &c, agent))
}
