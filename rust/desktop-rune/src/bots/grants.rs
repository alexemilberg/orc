//! What a bot may do without asking, because the user once chose Always allow (`BotGrants`).

use rune::{El, ScrollSpec, col, row};

use super::details::{Details, bot_id, of};
use super::model::tool_label;
use crate::app::App;
use crate::icons;
use crate::theme::{CONTROL, LABEL, RADIUS_SM, Theme};
use crate::ui::{self, Size};
use crate::ui::Scrolls as _;

pub fn refresh(app: &mut App) {
    let Some(bot) = bot_id(app) else { return };
    let own = bot.clone();
    app.load(format!("bot-grants:{bot}"), 100, move |api| api.bot_grants(&bot), move |app, res, _| {
        if let Some(d) = of(app, &own) {
            d.grants.take(res);
        }
    });
}

pub fn view(t: &Theme, d: &Details) -> El {
    let words = format!(
        "{} asks before it changes anything outside orc and, once it has a plugin, before it opens a web page that neither you nor a search gave it. What you answered with Always allow is listed here.",
        d.bot.name
    );
    let mut out = col().key("permissions").w_full().gap(12.0).child(ui::label(words, LABEL, t.muted).wrap());
    if let Some(e) = d.grant_failed.as_ref().or(d.grants.error.as_ref()) {
        out = out.child(ui::error_text(t, e));
    }
    match d.grants.items.as_deref() {
        None => out,
        Some([]) => out.child(ui::label("Nothing is always allowed.", LABEL, t.passive)),
        Some(grants) => {
            let rows = grants.iter().map(|g| {
                let (name, tool) = (tool_label(&g.tool), g.tool.clone());
                let again = ui::icon_button(&icons::X, format!("Ask again before: {name}")).help("Ask again").size(Size::Xs).on_press(move |app: &mut App| revoke(app, &tool));
                row()
                    .key(g.tool.clone())
                    .w_full()
                    .gap(4.0)
                    .py(4.0)
                    .pr(4.0)
                    .pl(6.0)
                    .center_y()
                    .radius(RADIUS_SM)
                    .hover(t.hover)
                    .child(ui::label(name, CONTROL, t.text).truncate().grow(1.0).shrink())
                    .child(again.build(t).key(format!("revoke-{}", g.tool)))
            });
            out.child(col().key("grants").mx(-6.0).self_stretch().max_h(320.0).scroll(ScrollSpec { stick_bottom: false }).children(rows).bar(t))
        }
    }
}

fn revoke(app: &mut App, tool: &str) {
    let Some(d) = app.bots.details.as_deref_mut() else { return };
    d.grant_failed = None;
    let (ask, own, tool) = (d.bot.id.clone(), d.bot.id.clone(), tool.to_owned());
    app.spawn(
        move |api| api.revoke_bot_grant(&ask, &tool),
        move |app, res, _| {
            if let Some(d) = of(app, &own) {
                d.grant_failed = res.err().map(|e| e.message);
                refresh(app);
            }
        },
    );
}
