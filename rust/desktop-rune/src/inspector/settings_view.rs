//! Settings → Appearance: how the file, diff and commit tabs show code, with a sample (`CodeViewSettings.tsx`).

use std::sync::{Arc, OnceLock};

use rune::{El, col, el, row};

use crate::app::App;
use crate::settings::controls::{self, Select, group, hint, setting};
use crate::settings::{palettes::THEMES, swatch};
use crate::theme::RADIUS_SM;
use crate::ui::Ui;
use crate::ui::Scrolls as _;

use super::code_look::{Choice, KEY, SIZES};
use super::fonts;
use super::parts::effect;
use super::sheet::{Diffed, Frame, Sheet, all_rows};
use super::workspace::Edit;

/// Stands for "no choice" in the selects.
const APP: &str = "";

fn set(app: &mut App, change: impl FnOnce(&mut Choice)) {
    change(&mut app.inspector.choice);
    let choice = app.inspector.choice.clone();
    app.prefs.set(KEY, &choice);
}

fn select(app: &App, ui: &mut Ui, key: &str, label: &str, value: &str, choices: Vec<controls::Choice>, on: fn(&mut Choice, Option<&str>)) -> El {
    let select = Select { key, label, value: Some(value), placeholder: "", disabled: false, choices };
    select.show(app, ui, move |app, value, _| set(app, |c| on(c, Some(value).filter(|v| *v != APP))))
}

pub fn view(app: &App, ui: &mut Ui) -> El {
    let t = ui.t.clone();
    // As the dialog around it, which has no room beside a name in a narrow window.
    let narrow = ui.size.0 < 640.0;
    let choice = &app.inspector.choice;
    let fonts = app.inspector.fonts.as_deref();
    // A chosen font stays in the list when it is no longer installed.
    let missing = choice.font.as_ref().filter(|f| !fonts.is_some_and(|all| all.contains(f)));
    let names = missing.into_iter().chain(fonts.unwrap_or_default());
    let list = [controls::Choice::new(APP, "Default")].into_iter().chain(names.map(|n| controls::Choice::new(n, n))).collect();
    let font = select(app, ui, "code-font", "Font", choice.font.as_deref().unwrap_or(APP), list, |c, v| c.font = v.map(str::to_owned));
    let list = SIZES.map(|s| controls::Choice::new(s.to_string(), format!("{s} px"))).into();
    let size = select(app, ui, "code-size", "Font size", &choice.size.to_string(), list, |c, v| c.size = v.and_then(|v| v.parse().ok()).unwrap_or(c.size));
    let (dark, line) = (t.dark, t.border);
    let named = THEMES.iter().map(|d| controls::Choice::new(d.id, d.label).icon(move || swatch(d, dark, line)));
    let list = [controls::Choice::new(APP, "Same as the app")].into_iter().chain(named).collect();
    let theme = select(app, ui, "code-theme", "Syntax theme", choice.theme.as_deref().unwrap_or(APP), list, |c, v| c.theme = v.map(str::to_owned));

    let look = app.inspector.look(ui);
    let sheet = Sheet::new(vec![Some(sample())], sample().parts(0, true), 0);
    let shown = row()
        .key("code-sample")
        .role("group")
        .label("Sample")
        .w_full()
        .radius(RADIUS_SM)
        .border(1.0, t.border)
        .fill(look.t.background)
        .scroll_x()
        .child(all_rows(app, &sheet, &look, &Plain))
        .bar_x(&t);
    let note = if missing.is_some() && fonts.is_some() { "This font is not installed here, so the default is shown." } else { "The fixed-width fonts on this computer." };
    let rows = vec![
        setting(&t, narrow, "Font", Some(hint(note, t.muted)), font),
        setting(&t, narrow, "Font size", None, size),
        setting(&t, narrow, "Syntax theme", Some(hint("Follows light and dark mode with the rest of the app.", t.muted)), theme),
        row().w_full().px(16.0).py(8.0).child(shown),
    ];
    let load = effect("code-fonts", |app, _| app.spawn(|_| fonts::fixed_width(), |app, found, _| app.inspector.fonts = Some(found)));
    col().w_full().child(load).child(group(&t, Some("Files and diffs"), rows))
}

/// The sample has neither bars nor notes.
struct Plain;

impl Frame for Plain {
    fn header(&self, _: &App, _: usize) -> El {
        el()
    }

    fn note(&self, _: &App, _: usize) -> El {
        el()
    }
}

fn sample() -> Arc<Diffed> {
    static SAMPLE: OnceLock<Arc<Diffed>> = OnceLock::new();
    let edit = || Edit {
        status: "modified".into(),
        old_text: Some("// Greets someone by name.\nfunction greet(name: string) {\n\treturn \"Hello \" + name;\n}\n".into()),
        new_text: Some("// Greets someone by name.\nfunction greet(name: string, times = 1) {\n\treturn `Hello ${name}! `.repeat(times);\n}\n".into()),
        ..Edit::default()
    };
    SAMPLE.get_or_init(|| Arc::new(Diffed::new(edit(), "sample.ts"))).clone()
}
