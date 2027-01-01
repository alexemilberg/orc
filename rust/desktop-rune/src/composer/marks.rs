//! The agents' logos (`AgentMark.tsx`).

use rune::{El, Icon, el};

use super::choices::harness_id;
use crate::ui::{Ui, glyph};

macro_rules! logos {
    ($($name:ident $file:literal)*) => {
        $(static $name: Icon = Icon::svg($file, include_str!(concat!("logos/", $file, ".svg")));)*
    };
}

logos! {
    CLAUDE_CODE "claude-code"
    CODEX "codex"
    CURSOR_DARK "cursor-dark"
    CURSOR_LIGHT "cursor-light"
    GROK_DARK "grok-dark"
    GROK_LIGHT "grok-light"
    OPENCODE_DARK "opencode-dark"
    OPENCODE_LIGHT "opencode-light"
}

pub fn agent_mark(ui: &Ui, harness: &str, size: f32) -> El {
    let dark = ui.t.dark;
    let logo = match harness_id(harness) {
        "claude-code" => &CLAUDE_CODE,
        "codex" => &CODEX,
        "cursor" => if dark { &CURSOR_DARK } else { &CURSOR_LIGHT },
        "grok" => if dark { &GROK_DARK } else { &GROK_LIGHT },
        "opencode" => if dark { &OPENCODE_DARK } else { &OPENCODE_LIGHT },
        _ => return el().size(size, size).radius(4.0).fill(ui.t.secondary),
    };
    glyph(logo, size, ui.t.text)
}
