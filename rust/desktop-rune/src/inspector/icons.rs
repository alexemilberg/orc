//! A file's icon by its kind (`FileIcon.tsx`, `lib/file-icon.ts`).

use rune::{Color, El, icon};

use crate::theme::Theme;

use super::file_icon_data::{Art, BY_EXTENSION, BY_NAME, ICONS};

/// Files the copied set has no icon for.
const MORE_NAMES: &[(&str, &str)] = &[("cargo.lock", "rust"), ("cargo.toml", "rust"), ("rust-toolchain.toml", "rust")];
const MORE_EXTENSIONS: &[(&str, &str)] = &[("lock", "text"), ("toml", "text")];

fn find(table: &[(&str, &'static str)], key: &str) -> Option<&'static str> {
    table.binary_search_by(|(k, _)| (*k).cmp(key)).ok().map(|at| table[at].1)
}

/// The name of a file's icon; `default` for a kind without one.
fn icon_name(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or_default().to_lowercase();
    find(BY_NAME, &name)
        .or_else(|| find(MORE_NAMES, &name))
        .or_else(|| name.match_indices('.').find_map(|(dot, _)| find(BY_EXTENSION, &name[dot + 1..]).or_else(|| find(MORE_EXTENSIONS, &name[dot + 1..]))))
        .unwrap_or("default")
}

pub fn hex(rgb: u32) -> Color {
    rune::hex(&format!("#{rgb:06x}")).unwrap_or(Color::BLACK)
}

fn art(t: &Theme, name: &str, size: f32) -> El {
    let of = |name: &str| ICONS.iter().find(|a| a.icon.name.strip_prefix("file-") == Some(name));
    let Art { icon: shape, ink } = of(name).or_else(|| of("default")).unwrap_or(&ICONS[0]);
    icon(shape, size).color(ink.map_or(t.text, |(light, dark)| hex(if t.dark { dark } else { light })))
}

pub fn file(t: &Theme, path: &str, size: f32) -> El {
    art(t, icon_name(path), size)
}

pub fn folder(t: &Theme, open: bool, size: f32) -> El {
    art(t, if open { "folder-open" } else { "folder" }, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_known_by_its_name_then_its_longest_extension() {
        let cases = [
            ("src/lib.rs", "rust"),
            ("Cargo.toml", "rust"),
            ("a/tsconfig.toml", "text"),
            ("src/App.tsx", "react"),
            ("src/a.test.ts", "typescript-test"),
            ("docs/CLAUDE.md", "claude"),
            (".gitignore", "git"),
            ("my.notes.md", "markdown"),
            ("LICENSE", "default"),
        ];
        for (path, icon) in cases {
            assert_eq!(icon_name(path), icon, "{path}");
        }
    }

    #[test]
    fn every_table_is_sorted_and_names_an_icon() {
        for table in [BY_NAME, BY_EXTENSION, MORE_NAMES, MORE_EXTENSIONS] {
            assert!(table.is_sorted_by_key(|(k, _)| *k));
            assert!(table.iter().all(|(_, icon)| ICONS.iter().any(|a| a.icon.name[5..] == **icon)));
        }
    }
}
