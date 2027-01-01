//! How the add-project dialog looks. Its steps and what they do are in `add.rs`.

use rune::{El, ScrollSpec, Tx, col, row};
use rune_kit::Dialog;

use super::add::{self, Add, Purpose, Step};
use super::calls::{clone_status, repository_name};
use super::fields::{Input, Select, field_label, font, shell};
use crate::app::App;
use crate::icons;
use crate::theme::{CONTROL, LABEL, RADIUS, SUBTITLE, Theme, weight};
use crate::ui::{self, Size, Ui, Variant, button, glyph, icon_button, label};
use crate::wire::LOCAL_DAEMON;
use crate::ui::Scrolls as _;

/// Where the project goes, in the words of the dialog.
struct Place {
    remote: bool,
    name: String,
}

pub fn dialog(app: &App, ui: &mut Ui) {
    let Some(a) = &app.projects.add else { return };
    let remote = a.daemon_id(app) != LOCAL_DAEMON;
    let name = match a.daemon(app) {
        _ if !remote => "this computer".to_owned(),
        Some(d) if app.data.daemons().len() > 1 => d.label.clone(),
        _ => "the server".to_owned(),
    };
    let place = Place { remote, name };
    let mut over = Vec::new();
    let (title, body) = match a.step {
        Step::Source => ("Add project".to_owned(), source_step(app, ui, a, &place, &mut over)),
        Step::Clone => ("Clone a repository".to_owned(), clone_step(app, &ui.t, a, &place)),
        Step::Create => ("Create a project".to_owned(), create_step(app, &ui.t, a, &place)),
        Step::Initialize => (if a.plain.as_ref().is_some_and(|p| p.unborn) { "Create the first commit?" } else { "Create a Git repository here?" }.to_owned(), initialize_step(&ui.t, a)),
        Step::Folder(Purpose::Add) => (format!("Open a folder on {}", place.name), folder_step(&ui.t, a, Purpose::Add)),
        Step::Folder(p @ Purpose::Destination) => ("Choose where to clone".to_owned(), folder_step(&ui.t, a, p)),
        Step::Folder(p @ Purpose::Location) => ("Choose where to create it".to_owned(), folder_step(&ui.t, a, p)),
    };
    let content = col().key(format!("step-{title}")).w_full().child(header(&ui.t, a, &title)).child(body);
    ui.dialog = true;
    Dialog::new("add-project", title)
        .header(false)
        .width((ui.size.0 - 24.0).min(560.0))
        .fit()
        .open(true)
        .on_close(add::close)
        .child(content)
        .build(&ui.t.kit, &mut ui.layer);
    ui.layer.append(&mut over);
}

fn header(t: &Theme, a: &Add, title: &str) -> El {
    let mut bar = row().w_full().gap(12.0).px(16.0).pt(12.0).center_y();
    let back = match a.step {
        Step::Source => None,
        Step::Folder(Purpose::Destination) => Some(Step::Clone),
        Step::Folder(Purpose::Location) => Some(Step::Create),
        // Back to the server's folders where the folder was chosen there.
        Step::Initialize if a.browser.listing.is_some() => Some(Step::Folder(Purpose::Add)),
        _ => Some(Step::Source),
    };
    if let Some(step) = back {
        bar = bar.child(
            icon_button(&icons::CHEVRON_LEFT, "Back")
                .variant(Variant::Secondary)
                .size(Size::Md)
                .disabled(a.busy)
                .on_press(move |app: &mut App, tx: &mut Tx| add::go(app, step, tx))
                .build(t)
                .key("add-back"),
        );
    }
    bar = bar.child(label(title, weight(SUBTITLE, 600.0), t.text).role("heading").wrap().grow(1.0).shrink());
    if back.is_none() {
        bar = bar.child(icon_button(&icons::X, "Close").size(Size::Xs).on_press(add::close).build(t).key("add-close"));
    }
    bar
}

fn footer(buttons: [El; 2]) -> El {
    row().w_full().px(16.0).pb(16.0).pt(16.0).gap(8.0).justify_end().children(buttons)
}

// ── Where from ──

fn source_step(app: &App, ui: &Ui, a: &Add, place: &Place, over: &mut Vec<El>) -> El {
    let t = &ui.t;
    let ready: Vec<(String, String)> = app.data.daemons().iter().filter(|d| d.state.is_ready()).map(|d| (d.id.clone(), d.label.clone())).collect();
    let mut out = col().w_full();
    if ready.len() > 1 {
        let chosen = a.daemon_id(app);
        let select = Select { key: "add-daemon", name: "Chats run on", options: &ready, value: &chosen, disabled: a.busy };
        out = out.child(
            row()
                .w_full()
                .px(16.0)
                .pt(16.0)
                .gap(12.0)
                .center_y()
                .child(label("Chats run on", CONTROL, t.muted))
                .child(ui::space())
                .child(select.build(app, ui, over, add::choose_daemon)),
        );
    }
    let from = tile(t, "add-clone", glyph(&icons::GIT_BRANCH, 16.0, t.muted), "Clone a repository", format!("From a Git URL, onto {}.", place.name), a.busy)
        .on_press(|app: &mut App, tx: &mut Tx| add::go(app, Step::Clone, tx));
    let mark = if a.busy { ui::spinner(t, 16.0, t.muted) } else { glyph(&icons::FOLDER_OPEN, 16.0, t.muted) };
    let open = tile(t, "add-folder", mark, "Open a folder", format!("Already on {}, with Git or without.", place.name), a.busy).on_press(add::open_folder);
    let create = tile(t, "add-create", glyph(&icons::FOLDER_PLUS, 16.0, t.muted), "Create a project", format!("A new folder and Git repository on {}.", place.name), a.busy)
        .on_press(|app: &mut App, tx: &mut Tx| add::go(app, Step::Create, tx));
    out = out.child(col().w_full().gap(8.0).padding(16.0).children([open, from, create]));
    if let Some(e) = &a.error {
        out = out.child(col().w_full().px(16.0).pb(16.0).child(ui::error_text(t, e)));
    }
    out
}

fn tile(t: &Theme, key: &str, mark: El, title: &str, line: String, disabled: bool) -> El {
    let e = col()
        .key(key)
        .role("button")
        .label(format!("{title}. {line}"))
        .w_full()
        .gap(4.0)
        .padding(12.0)
        .radius(RADIUS)
        .fill(t.hover)
        .hover_fill(t.active)
        .focusable(true)
        .child(row().gap(8.0).center_y().child(mark).child(label(title, weight(CONTROL, 500.0), t.text)))
        .child(label(line, LABEL, t.muted).wrap().w_full().pl(24.0));
    if disabled { e.disabled(true).inert().opacity(0.5) } else { e }
}

// ── Clone ──

fn clone_step(app: &App, t: &Theme, a: &Add, place: &Place) -> El {
    let target = repository_name(&a.url.text).and_then(|name| a.target(app, &name));

    let url = Input {
        key: "clone-url",
        label: "Repository URL",
        placeholder: "git@github.com:owner/repo.git",
        mono: true,
        invalid: a.error.is_some(),
        disabled: a.busy,
    }
    .build(t, &a.url, |app| app.projects.add.as_mut().map(|a| &mut a.url), |app, _| add::clone(app));

    let destination = destination_field(app, t, a, "Destination", add::clone);

    let hint = match target {
        Some(target) => {
            let end = if place.remote { format!(" on {}.", place.name) } else { ".".into() };
            format!("{} {target}{end}", if a.busy { "Cloning into" } else { "Clones into" })
        }
        None => "Private repositories use the Git credentials of the machine the daemon runs on.".into(),
    };
    let mut fields = col()
        .w_full()
        .px(16.0)
        .pt(16.0)
        .pb(4.0)
        .gap(16.0)
        .child(col().w_full().gap(8.0).child(field_label(t, "Repository URL", 600.0)).child(url))
        .child(
            col().w_full().gap(8.0).child(field_label(t, "Destination", 600.0)).child(destination).child(label(hint, LABEL, t.muted).key("clone-hint").wrap_anywhere()),
        );
    if let Some(e) = &a.error {
        fields = fields.child(ui::error_text(t, e).key("clone-error"));
    }
    let mut out = col().w_full().child(fields);
    if a.busy {
        out = out.child(
            row()
                .key("clone-progress")
                .role("status")
                .w_full()
                .px(16.0)
                .pt(12.0)
                .gap(8.0)
                .center_y()
                .child(ui::spinner(t, 16.0, t.muted))
                .child(label(clone_status(a.progress.as_ref()), LABEL, t.muted).truncate().shrink()),
        );
    }
    let cancel = button("Cancel", Variant::Secondary).on_press(if a.busy { add::cancel_clone } else { add::close });
    let go = button(if a.busy { "Cloning…" } else { "Clone" }, Variant::Primary).disabled(a.busy || a.url.text.trim().is_empty()).on_press(add::clone);
    out.child(footer([cancel.build(t).key("clone-cancel"), go.build(t).key("clone-start")]))
}

/// Where a clone or a new project goes: typed, or chosen with the button at its end.
fn destination_field(app: &App, t: &Theme, a: &Add, name: &'static str, submit: fn(&mut App)) -> El {
    let default_parent = a.default_parent(app);
    let placeholder = default_parent.as_deref().unwrap_or("The daemon's repos folder");
    let field = rune_kit::TextInput::new(&a.destination)
        .plain()
        .label(name)
        .placeholder(placeholder)
        .text_style(font(true))
        .height(30.0)
        .width(None)
        .leading_icon(&icons::FOLDER)
        .disabled(a.busy)
        .on_edit_opt(|app: &mut App| app.projects.add.as_mut().map(|a| &mut a.destination))
        .on_submit(move |app: &mut App, _| submit(app))
        .build(&t.kit);
    let choose = button("Choose", Variant::Ghost).disabled(a.busy).on_press(add::choose_destination).build(t).key("clone-choose").radius(0.0).px(16.0);
    shell(t, a.destination.focused, false)
        .key("clone-destination")
        .h(32.0)
        .pl(4.0)
        .center_y()
        .clip_rounded(RADIUS)
        .child(col().grow(1.0).shrink().child(field))
        .child(rune::el().w(1.0).h(32.0).fill(t.border))
        .child(choose)
}

// ── A new repository ──

fn create_step(app: &App, t: &Theme, a: &Add, place: &Place) -> El {
    let name = Input { key: "project-name", label: "Name", placeholder: "my-project", mono: false, invalid: a.error.is_some(), disabled: a.busy }.build(
        t,
        &a.name,
        |app| app.projects.add.as_mut().map(|a| &mut a.name),
        |app, _| add::create(app),
    );
    let typed = a.name.text.trim();
    let hint = match a.target(app, typed).filter(|_| !typed.is_empty()) {
        Some(target) if place.remote => format!("Creates {target} on {}.", place.name),
        Some(target) => format!("Creates {target}."),
        None => "A new folder with this name is made here.".into(),
    };
    let mut fields = col()
        .w_full()
        .px(16.0)
        .pt(16.0)
        .pb(4.0)
        .gap(16.0)
        .child(col().w_full().gap(8.0).child(field_label(t, "Name", 600.0)).child(name))
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(field_label(t, "Location", 600.0))
                .child(destination_field(app, t, a, "Location", add::create))
                .child(label(hint, LABEL, t.muted).key("create-hint").wrap_anywhere()),
        );
    if let Some(e) = &a.error {
        fields = fields.child(ui::error_text(t, e).key("create-error"));
    }
    let cancel = button("Cancel", Variant::Secondary).disabled(a.busy).on_press(add::close).build(t).key("create-cancel");
    let go = button(if a.busy { "Creating…" } else { "Create project" }, Variant::Primary).disabled(a.busy || typed.is_empty()).on_press(add::create);
    col().w_full().child(fields).child(footer([cancel, go.build(t).key("create-start")]))
}

fn initialize_step(t: &Theme, a: &Add) -> El {
    let Some(plain) = &a.plain else { return col() };
    let what = if plain.unborn {
        "This repository has no commits yet, and chats start from one. Its files go into a first commit, except what .gitignore leaves out."
    } else {
        "This folder is not a Git repository yet. Its files go into a first commit, except what .gitignore leaves out."
    };
    let mut body = col()
        .w_full()
        .px(16.0)
        .pt(16.0)
        .pb(4.0)
        .gap(12.0)
        .child(label(&plain.path, CONTROL.mono(), t.text).key("initialize-path").wrap_anywhere())
        .child(label(what, CONTROL, t.muted).wrap().w_full());
    if let Some(outer) = &plain.inside {
        let note = format!("It is inside the repository {outer}. To work on that one, open its folder instead.");
        body = body.child(label(note, CONTROL, t.text).key("initialize-inside").wrap_anywhere().w_full());
    }
    if let Some(e) = &a.error {
        body = body.child(ui::error_text(t, e).key("initialize-error"));
    }
    let name = match (a.busy, plain.unborn) {
        (true, _) => "Creating…",
        (_, true) => "Create first commit",
        _ => "Create repository",
    };
    let cancel = button("Cancel", Variant::Secondary).disabled(a.busy).on_press(add::close).build(t).key("initialize-cancel");
    let go = button(name, Variant::Primary).disabled(a.busy).on_press(add::initialize).build(t).key("initialize-start");
    col().w_full().child(body).child(footer([cancel, go]))
}

// ── A server's folders ──

fn folder_step(t: &Theme, a: &Add, purpose: Purpose) -> El {
    let b = &a.browser;
    let at_root = b.listing.as_ref().is_none_or(|l| l.parent == l.path);
    let path = b.listing.as_ref().map_or("…", |l| &l.path);
    let up = icon_button(&icons::CHEVRON_UP, "Up one folder")
        .disabled(at_root || b.loading || a.busy)
        .on_press(|app: &mut App| {
            let parent = app.projects.add.as_ref().and_then(|a| Some(a.browser.listing.as_ref()?.parent.clone()));
            add::browse(app, parent);
        })
        .build(t)
        .key("folder-up");
    let bar = row()
        .w_full()
        .px(16.0)
        .pt(16.0)
        .gap(8.0)
        .center_y()
        .child(up)
        .child(label(path, CONTROL.mono(), t.text).key("folder-path").truncate().help_when_truncated(path).grow(1.0).shrink());

    let line = |e: El| row().w_full().px(12.0).py(8.0).child(e);
    let mut list = col().key("folders").w_full().h(288.0).py(4.0).radius(RADIUS).fill(t.input.alpha(t.input.a * 0.5)).busy(b.loading).scroll(ScrollSpec { stick_bottom: false });
    list = match (&b.error, &b.listing) {
        (Some(e), _) => list.child(line(ui::error_text(t, e))),
        (None, None) => list.child(line(ui::loading(t, "Loading folders"))),
        (None, Some(l)) if l.entries.is_empty() => list.child(line(label("No folders here.", LABEL, t.muted))),
        (None, Some(l)) => list.children(l.entries.iter().map(|entry| {
            let path = entry.path.clone();
            let e = row()
                .key(format!("folder-{}", entry.name))
                .label(entry.name.clone())
                .w_full()
                .h(32.0)
                .px(12.0)
                .gap(8.0)
                .center_y()
                .hover(t.hover)
                .focusable(true)
                .child(glyph(if entry.git_repo { &icons::FOLDER_GIT_2 } else { &icons::FOLDER }, 14.0, t.muted))
                .child(label(&entry.name, CONTROL, t.text).truncate().grow(1.0).shrink());
            let e = if entry.git_repo { e.child(label("Git repository", LABEL, t.muted)) } else { e };
            if b.loading || a.busy { e.disabled(true).opacity(0.5) } else { e.on_press(move |app: &mut App| add::browse(app, Some(path.clone()))) }
        })),
    };
    if b.listing.as_ref().is_some_and(|l| l.truncated) {
        list = list.child(line(label("Only the first 500 folders are shown.", LABEL, t.muted)));
    }

    let mut out = col().w_full().child(bar).child(col().w_full().px(16.0).pt(8.0).child(list.bar(t)));
    if let Some(e) = &a.error {
        out = out.child(col().w_full().px(16.0).pt(12.0).child(ui::error_text(t, e)));
    }
    let done = match purpose {
        _ if a.busy => "Adding…",
        Purpose::Add => "Add this folder",
        Purpose::Destination | Purpose::Location => "Use this folder",
    };
    let cancel = button("Cancel", Variant::Secondary).on_press(add::close).build(t).key("folder-cancel");
    let choose = button(done, Variant::Primary).disabled(b.listing.is_none() || b.loading || a.busy).on_press(add::use_folder).build(t).key("folder-use");
    out.child(footer([cancel, choose]))
}
