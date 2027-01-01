//! What a chat runs with: agent and model, effort, permissions and plan mode (`ComposerSettings.tsx`).

use std::rc::Rc;

use rune::{Color, El, FocusGroupAxis, Icon, ScrollSpec, Tx, col, el, row};
use rune_kit::{Kit, Placement, Popover, headless};

use super::choices::{self, HARNESSES, Pick, effort_label, harness_id, harness_name, permission_label};
use super::marks::agent_mark;
use super::{Choice, OnChoice, Source, load_models, models_of};
use crate::app::App;
use crate::icons;
use crate::theme::{CAPTION, CONTROL, LABEL, MICRO, RADIUS, RADIUS_LG, Theme, weight};
use crate::ui::{self, Size, Ui, Variant, glyph, hairline, label};
use crate::wire::{ModelsResponse, PermissionModeChoice, TurnSettings};
use crate::ui::Scrolls as _;

type OnPick = Rc<dyn Fn(&mut App, Pick, &mut Tx)>;

/// One box's pickers.
pub struct Picker {
    /// Names its menus.
    pub key: String,
    pub harness: String,
    /// Read again each time a menu opens.
    pub source: Source,
    pub catalog: Option<Rc<ModelsResponse>>,
    pub settings: TurnSettings,
    /// The chat has started: its agent stays.
    pub fixed: bool,
    /// A plain chat's or bot's: only the agents that can run one.
    pub plain: bool,
    pub disabled: bool,
    pub on: OnPick,
}

impl Picker {
    fn modes(&self) -> Vec<PermissionModeChoice> {
        self.catalog.as_ref().map(|c| c.permission_modes.clone()).filter(|m| !m.is_empty()).unwrap_or_else(choices::fallback_modes)
    }
}

// ── Shared parts ──

struct Trigger<'a> {
    menu: String,
    lead: El,
    text: &'a str,
    max: f32,
    caret: bool,
    label: String,
    help: &'a str,
}

/// A 28px ghost pill, muted until hovered or open.
fn trigger(app: &App, t: &Theme, p: &Picker, x: Trigger) -> El {
    let open = app.is_open(&x.menu);
    let ink = if open { t.text } else { t.muted };
    let mut e = row()
        .key(format!("{}-button", x.menu))
        .role("button")
        .label(x.label)
        .help(x.help)
        .expanded(open)
        .h(28.0)
        .px(if x.caret { 8.0 } else { 12.0 })
        .gap(4.0)
        .center_y()
        .shrink()
        .radius(RADIUS_LG)
        .hover(t.hover)
        .press_fill(t.active)
        .focusable(true)
        .child(x.lead)
        .child(label(x.text, CONTROL, ink).truncate().shrink().max_w(x.max));
    if x.caret {
        e = e.child(glyph(&icons::CHEVRON_DOWN, 13.0, ink));
    }
    if p.disabled {
        return e.disabled(true).opacity(0.5);
    }
    let (menu, source) = (x.menu, p.source.clone());
    e.on_press(move |app: &mut App, tx: &mut Tx| {
        app.toggle_menu(&menu);
        app.composer.effort_drag = None;
        if app.is_open(&menu) {
            load_models(app, &source);
            tx.focus_when_shown_in(format!("{menu}-content"), "current", false);
        }
    })
}

/// Panels have larger corners than the kit's.
fn panel_kit(t: &Theme) -> Kit {
    let mut kit = t.kit.clone();
    kit.radius.md = RADIUS_LG;
    kit
}

/// Not blocking: one click on the text both closes the menu and focuses it.
fn popover(app: &App, menu: &str, trigger: El, name: &str, width: f32, place: Placement, padding: f32) -> Popover {
    Popover::new(menu)
        .trigger(trigger)
        .open(app.is_open(menu))
        .placement(place)
        .gutter(6.0)
        .padding(padding)
        .width(width)
        .label(name)
        .non_blocking_dismiss(true)
        .on_close_tx(|app: &mut App, _: &mut Tx| app.close_menu())
}

/// A row of a menu; the chosen one takes focus as it opens.
fn choice_row(t: &Theme, name: &str, active: bool, on: OnPick, pick: Pick) -> El {
    let mut e = row().w_full().px(8.0).py(6.0).gap(10.0).radius(RADIUS).label(name).hover(t.hover).focusable(true);
    if active {
        e = e.key("current").fill(t.hover);
    }
    e.on_press(move |app: &mut App, tx: &mut Tx| {
        app.close_menu();
        on(app, pick.clone(), tx);
    })
}

// ── Agent and model ──

pub fn agent_model(app: &App, ui: &mut Ui, p: &Picker) -> El {
    let t = ui.t.clone();
    let menu = format!("{}-model", p.key);
    let models = p.catalog.as_ref().map(|c| c.models.as_slice()).unwrap_or_default();
    let agent = harness_name(&p.harness);
    let chosen = choices::model_label(models, p.settings.model.as_deref());
    let button = trigger(
        app,
        &t,
        p,
        Trigger {
            menu: menu.clone(),
            lead: agent_mark(ui, &p.harness, 14.0),
            text: chosen,
            max: 230.0,
            caret: false,
            label: format!("Agent and model: {agent}, {chosen}"),
            help: "Agent and model",
        },
    );
    if !app.is_open(&menu) {
        return popover(app, &menu, button, "Agent and model", 256.0, Placement::TopStart, 4.0).build(&panel_kit(&t), &mut ui.layer);
    }

    let mut rail = row().role("radiogroup").label("Agents").gap(2.0).pb(4.0).focus_group().focus_group_axis(FocusGroupAxis::Horizontal);
    for (id, name, plain_chats) in HARNESSES {
        if p.plain && !plain_chats {
            continue;
        }
        let checked = id == harness_id(&p.harness);
        let held = p.fixed && !checked;
        let name = if held { format!("{name} (Starts with the chat)") } else { name.to_owned() };
        let mut item = row()
            .key(format!("agent-{id}"))
            .role("radio")
            .checked(checked)
            .label(name.clone())
            .help(name)
            .size(26.0, 26.0)
            .center()
            .radius(RADIUS)
            .child(agent_mark(ui, id, 20.0));
        if checked {
            item = item.fill(t.active);
        } else if held {
            item = item.opacity(0.4);
        } else {
            let on = p.on.clone();
            item = item.hover(t.hover).on_press(move |app: &mut App, tx: &mut Tx| on(app, Pick::Harness(id.to_owned()), tx));
        }
        rail = rail.child(item.focusable(true));
    }

    let list = if models.is_empty() {
        let none = format!("The models appear once {agent} has started in a chat. Until then it uses its default.");
        row().w_full().px(8.0).py(6.0).child(label(none, LABEL, t.muted).wrap())
    } else {
        let selected = choices::selected_model(models, &p.settings);
        let rows = models.iter().map(|m| {
            let name = choices::model_row_label(m);
            let active = selected == Some(m.id.as_str());
            let row = choice_row(&t, name, active, p.on.clone(), Pick::model(m, &p.settings)).role("menuitemradio").checked(active).center_y();
            let row = row.child(label(name, LABEL, t.text).truncate().grow(1.0).shrink());
            row.children(choices::resolves_to(m).map(|hint| label(hint, MICRO, t.muted.alpha(0.7))))
        });
        col().w_full().gap(1.0).max_h(288.0).scroll(ScrollSpec { stick_bottom: false }).focus_group().children(rows).bar(&t)
    };
    popover(app, &menu, button, "Agent and model", 256.0, Placement::TopStart, 4.0)
        .child(rail)
        .child(hairline(&t))
        .child(row().px(8.0).pt(8.0).pb(6.0).child(label(agent, MICRO, t.passive)))
        .child(list)
        .build(&panel_kit(&t), &mut ui.layer)
}

// ── Effort ──

/// None for a model without levels.
pub fn effort(app: &App, ui: &mut Ui, p: &Picker) -> Option<El> {
    let t = ui.t.clone();
    let menu = format!("{}-effort", p.key);
    let e = choices::efforts(&p.catalog.as_ref()?.models, &p.settings)?;
    let last = e.levels.len() - 1;
    let dragged = app.composer.effort_drag.as_ref().filter(|(k, _)| *k == menu).map(|(_, at)| (*at).min(last));
    let shown = dragged.or(e.current);
    let name = shown.map_or("Default".into(), |i| effort_label(&e.levels[i]));
    let button = trigger(
        app,
        &t,
        p,
        Trigger {
            menu: menu.clone(),
            lead: glyph(&icons::GAUGE, 14.0, if app.is_open(&menu) { t.text } else { t.muted }),
            text: &name,
            max: 120.0,
            caret: true,
            label: format!("Effort: {name}"),
            help: "Effort: how hard the model thinks",
        },
    );
    let pop = popover(app, &menu, button, "Effort", 256.0, Placement::TopStart, 12.0);
    if !app.is_open(&menu) {
        return Some(pop.build(&panel_kit(&t), &mut ui.layer));
    }
    let title = row().gap(4.0).child(label("Effort", LABEL, t.muted)).child(label(&name, weight(LABEL, 500.0), t.text));
    let mut head = row().w_full().h(24.0).gap(8.0).center_y().justify_between().child(title);
    if !e.is_default {
        let on = p.on.clone();
        let reset = ui::button("Use default", Variant::Quiet).size(Size::Xs).on_press(move |app: &mut App, tx: &mut Tx| {
            // The button goes away: keep the keyboard on the slider.
            tx.focus("current", false);
            on(app, Pick::Effort("default".into()), tx);
        });
        head = head.child(reset.build(&t).key("use-default"));
    } else if e.current.is_some() && dragged.is_none() {
        head = head.child(label("Default", MICRO, t.passive));
    }
    let names: Vec<String> = e.levels.iter().map(|l| effort_label(l)).collect();
    let ends = row().w_full().justify_between().a11y_hidden().child(label(&names[0], MICRO, t.passive));
    let ends = if last > 0 { ends.child(label(&names[last], MICRO, t.passive)) } else { ends };
    let (on, levels, own) = (p.on.clone(), e.levels.clone(), menu.clone());
    let slider = step_slider(&t, &names, shown, move |app, step, done, tx| {
        if done {
            app.composer.effort_drag = None;
            on(app, Pick::Effort(levels[step].clone()), tx);
        } else {
            app.composer.effort_drag = Some((own.clone(), step));
        }
    });
    Some(pop.child(col().w_full().gap(1.0).child(head).child(slider).child(ends)).build(&panel_kit(&t), &mut ui.layer))
}

/// A slider over named steps with a dot for each. With no value the thumb rests dimmed in the middle.
fn step_slider(t: &Theme, names: &[String], value: Option<usize>, on: impl Fn(&mut App, usize, bool, &mut Tx) + 'static) -> El {
    const W: f32 = 232.0;
    const THUMB: f32 = 16.0;
    let last = names.len() - 1;
    let at = value.unwrap_or(last / 2);
    let x = |i: usize| (W - THUMB) * i as f32 / last.max(1) as f32;
    let mut look = el().w(W).h(24.0).child(el().absolute(0.0, 10.0).size(W, 4.0).radius(2.0).fill(t.text.alpha(0.15)));
    if value.is_some() {
        look = look.child(el().absolute(0.0, 10.0).size(x(at) + THUMB / 2.0, 4.0).radius(2.0).fill(t.primary));
    }
    for i in 0..names.len() {
        let ink = if value.is_some_and(|v| i <= v) { t.background } else { t.text.alpha(0.4) };
        look = look.child(el().absolute(x(i) + 6.0, 10.0).size(4.0, 4.0).radius(2.0).fill(ink));
    }
    let edge = if value.is_some() { t.primary } else { t.text.alpha(0.4) };
    look = look.child(el().absolute(x(at), 4.0).size(THUMB, THUMB).radius(THUMB / 2.0).border(2.0, edge).fill(t.background));
    let ring = t.ring;
    headless::Slider::new("current", at as f32)
        .range(0.0..=last.max(1) as f32)
        .step(1.0)
        .keyboard_step(1.0)
        .knob_size(THUMB)
        .label("Effort")
        .value_text(value.map_or("Default", |i| &names[i]))
        // One step has nowhere to go.
        .disabled(last == 0)
        .on_change_tx(move |app: &mut App, v, done, tx: &mut Tx| on(app, (v.round().max(0.0) as usize).min(last), done, tx))
        .content(look)
        .build()
        .radius(12.0)
        .focus_ring(2.0, 2.0, ring)
}

// ── Fast mode ──

/// A switch for fast mode. None for a model without it.
pub fn fast(ui: &Ui, p: &Picker) -> Option<El> {
    let t = &ui.t;
    let now = choices::fast(&p.catalog.as_ref()?.models, &p.settings)?;
    let help = if now { "Fast mode is on. Click to turn it off" } else { "Turn on fast mode: quicker answers, may cost more" };
    let e = row()
        .key(format!("{}-fast", p.key))
        .role("switch")
        .checked(now)
        .label("Fast mode")
        .help(help)
        .h(28.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(RADIUS_LG)
        .hover(t.hover)
        .press_fill(t.active)
        .focusable(true)
        .child(label("Fast", CONTROL, if now { t.text } else { t.muted }))
        .child(switch(t, now));
    if p.disabled {
        return Some(e.disabled(true).opacity(0.5));
    }
    let on = p.on.clone();
    Some(e.on_press(move |app: &mut App, tx: &mut Tx| on(app, Pick::Fast(!now), tx)))
}

// ── Permissions ──

fn permission_icon(mode: &str) -> &'static Icon {
    match mode {
        "bypass-permissions" => &icons::SHIELD_ALERT,
        "accept-edits" => &icons::PENCIL_LINE,
        "auto" => &icons::SHIELD_CHECK,
        _ => &icons::HAND,
    }
}

/// The approval mode, with plan mode as a switch at the foot of its menu.
pub fn permission(app: &App, ui: &mut Ui, p: &Picker) -> El {
    let t = ui.t.clone();
    let menu = format!("{}-permission", p.key);
    let all = p.modes();
    let now = choices::selected_approval(&p.settings);
    let named = choices::approval_choices(&all).find(|c| c.approval_mode == now).map(permission_label);
    let name = named.unwrap_or_else(|| permission_label(&PermissionModeChoice { approval_mode: now.into(), ..Default::default() }));
    // Never asking is a standing risk: its shield keeps a warning tint.
    let ink = |mode: &str, rest: Color| if mode == "bypass-permissions" { t.needs_you } else { rest };
    let button = trigger(
        app,
        &t,
        p,
        Trigger {
            menu: menu.clone(),
            lead: glyph(permission_icon(now), 14.0, ink(now, if app.is_open(&menu) { t.text } else { t.muted })),
            text: &name,
            max: 134.0,
            caret: true,
            label: format!("Permissions: {name}"),
            help: "Approval policy for the next turn",
        },
    );
    let pop = popover(app, &menu, button, "Permissions", 320.0, Placement::TopEnd, 4.0);
    if !app.is_open(&menu) {
        return pop.build(&panel_kit(&t), &mut ui.layer);
    }
    let mut list = col().w_full().gap(1.0).focus_group();
    for c in choices::approval_choices(&all) {
        let mode = c.approval_mode.as_str();
        let (active, name) = (mode == now, permission_label(c));
        let mut words = col().grow(1.0).shrink().gap(2.0).child(label(&name, LABEL, ink(mode, t.text)));
        if let Some(d) = &c.description {
            let quiet = if mode == "bypass-permissions" { t.needs_you.alpha(0.8) } else { t.muted };
            words = words.child(label(d, CAPTION, quiet).wrap());
        }
        let mut row = choice_row(&t, &name, active, p.on.clone(), Pick::Approval(mode.to_owned()))
            .role("menuitemradio")
            .checked(active)
            .gap(12.0)
            .items_start()
            .child(glyph(permission_icon(mode), 16.0, ink(mode, t.muted)))
            .child(words);
        if active {
            row = row.child(el().pt(2.0).child(glyph(&icons::CHECK, 14.0, t.text)));
        }
        list = list.child(row);
    }
    if choices::offers_plan(&all) {
        let on = p.settings.plan_mode == Some(true);
        let plan = choice_row(&t, "Plan mode", false, p.on.clone(), Pick::Plan(!on))
            .key("plan-mode")
            .role("menuitemcheckbox")
            .checked(on)
            .px(12.0)
            .py(8.0)
            .gap(12.0)
            .center_y()
            .child(glyph(&icons::LIST_TODO, 16.0, t.muted))
            .child(label("Plan mode", LABEL, t.text).grow(1.0))
            .child(switch(&t, on));
        list = list.child(el().w_full().py(4.0).child(hairline(&t))).child(plan);
    }
    pop.child(list).build(&panel_kit(&t), &mut ui.layer)
}

/// A switch's look inside a row; the row itself is the control.
fn switch(t: &Theme, on: bool) -> El {
    let knob = el().absolute(if on { 14.0 } else { 2.0 }, 2.0).size(12.0, 12.0).radius(6.0).fill(t.background);
    el().size(28.0, 16.0).radius(8.0).fill(if on { t.primary } else { t.text.alpha(0.2) }).a11y_hidden().child(knob)
}

/// While plan mode is on: a pressed pill that turns it off.
pub fn plan_pill(ui: &Ui, p: &Picker) -> Option<El> {
    if p.settings.plan_mode != Some(true) {
        return None;
    }
    let t = &ui.t;
    let on = p.on.clone();
    let e = row()
        .key(format!("{}-plan", p.key))
        .role("button")
        .label("Plan mode is on. Turn it off")
        .help("Plan mode is on. Click to turn it off")
        .h(28.0)
        .px(9.0)
        .gap(6.0)
        .center_y()
        .radius(RADIUS_LG)
        .fill(t.active)
        .focusable(true)
        .child(glyph(&icons::LIST_TODO, 14.0, t.text))
        .child(label("Plan", LABEL, t.text));
    Some(if p.disabled { e.disabled(true).opacity(0.5) } else { e.on_press(move |app: &mut App, tx: &mut Tx| on(app, Pick::Plan(false), tx)) })
}

// ── For other pages' forms ──

fn for_choice(app: &App, key: &str, daemon: &str, now: &Choice, plain: bool, on: OnChoice) -> Picker {
    let source = Source::Agent { daemon: daemon.to_owned(), agent: harness_id(&now.harness).to_owned() };
    let was = now.clone();
    Picker {
        key: key.to_owned(),
        harness: now.harness.clone(),
        catalog: models_of(app, &source),
        source,
        settings: now.settings(),
        fixed: false,
        plain,
        disabled: app.data.daemon(daemon).is_none_or(|d| !d.state.is_ready()),
        on: Rc::new(move |app: &mut App, pick: Pick, tx: &mut Tx| on(app, pick.choose(&was), tx)),
    }
}

/// `model_picker` for plain chats and bots: only the agents that can run one.
pub fn plain_model_picker(app: &App, ui: &mut Ui, key: &str, daemon: &str, now: &Choice, on: OnChoice) -> El {
    agent_model(app, ui, &for_choice(app, key, daemon, now, true, on))
}

/// The model's effort levels; empty when it has none.
pub fn effort_picker(app: &App, ui: &mut Ui, key: &str, daemon: &str, now: &Choice, on: OnChoice) -> El {
    effort(app, ui, &for_choice(app, key, daemon, now, false, on)).unwrap_or_else(el)
}

