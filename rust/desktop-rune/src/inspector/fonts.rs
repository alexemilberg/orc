//! The fixed-width fonts installed on this computer, by name, read from the font files themselves.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use super::code_look::is_font_name;

/// Where fonts live, for every user and for this one.
fn folders() -> Vec<PathBuf> {
    let home = std::env::home_dir().unwrap_or_default();
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
    if cfg!(windows) {
        [env("WINDIR").map(|d| d.join("Fonts")), env("LOCALAPPDATA").map(|d| d.join("Microsoft/Windows/Fonts"))].into_iter().flatten().collect()
    } else if cfg!(target_os = "macos") {
        vec!["/System/Library/Fonts".into(), "/Library/Fonts".into(), home.join("Library/Fonts")]
    } else {
        vec!["/usr/share/fonts".into(), "/usr/local/share/fonts".into(), home.join(".local/share/fonts"), home.join(".fonts")]
    }
}

/// Reads every font file: run it off the UI thread.
pub fn fixed_width() -> Vec<String> {
    let mut names = Vec::new();
    let mut waiting: Vec<(PathBuf, usize)> = folders().into_iter().map(|d| (d, 0)).collect();
    while let Some((dir, depth)) = waiting.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth < 5 {
                    waiting.push((path, depth + 1));
                }
            } else if path.extension().is_some_and(|e| ["ttf", "otf", "ttc"].iter().any(|x| e.eq_ignore_ascii_case(x))) {
                names.extend(families(&path).unwrap_or_default());
            }
        }
    }
    // "SimSun-ExtB" and its like hold only rare characters.
    names.retain(|n| is_font_name(n) && !n.starts_with('.') && !n.contains("-Ext"));
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

fn bytes(file: &mut File, at: u32, len: usize) -> Option<Vec<u8>> {
    let mut out = vec![0; len];
    file.seek(SeekFrom::Start(u64::from(at))).ok()?;
    file.read_exact(&mut out).ok()?;
    Some(out)
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The fixed-width families in one file; a collection (`.ttc`) has several fonts.
fn families(path: &Path) -> Option<Vec<String>> {
    let mut file = File::open(path).ok()?;
    let head = bytes(&mut file, 0, 12)?;
    if &head[..4] != b"ttcf" {
        return Some(family(&mut file, 0).into_iter().collect());
    }
    let count = u32_at(&head, 8)?.min(64) as usize;
    let offsets = bytes(&mut file, 12, count * 4)?;
    Some((0..count).filter_map(|i| family(&mut file, u32_at(&offsets, i * 4)?)).collect())
}

fn family(file: &mut File, start: u32) -> Option<String> {
    let count = u16_at(&bytes(file, start, 12)?, 4)? as usize;
    let tables = bytes(file, start.checked_add(12)?, count * 16)?;
    let table = |tag: &[u8]| {
        let record = tables.as_chunks::<16>().0.iter().find(|r| &r[..4] == tag)?;
        Some((u32_at(record, 8)?, u32_at(record, 12)? as usize))
    };
    // `isFixedPitch`.
    if u32_at(&bytes(file, table(b"post")?.0, 16)?, 12)? == 0 {
        return None;
    }
    let (at, len) = table(b"name")?;
    family_name(&bytes(file, at, len.min(1 << 20))?)
}

/// The family from a `name` table: the typographic one (16) before the older one of four styles (1), in English.
fn family_name(b: &[u8]) -> Option<String> {
    let texts = u16_at(b, 4)? as usize;
    let mut best: Option<(u8, String)> = None;
    for i in 0..u16_at(b, 2)? as usize {
        let field = |n: usize| u16_at(b, 6 + i * 12 + n * 2);
        let (platform, language, name) = (field(0)?, field(2)?, field(3)?);
        let rank = match (platform, language, name) {
            (3, 0x409, 16) => 4,
            (3, 0x409, 1) => 3,
            (3 | 0, _, 16) => 2,
            (3 | 0, _, 1) => 1,
            _ => continue,
        };
        if best.as_ref().is_some_and(|(r, _)| *r >= rank) {
            continue;
        }
        let from = texts + field(5)? as usize;
        let Some(raw) = b.get(from..from + field(4)? as usize) else { continue };
        let units: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
        best = Some((rank, String::from_utf16_lossy(&units)));
    }
    best.map(|(_, name)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_table_gives_its_typographic_english_family() {
        let names = [(3u16, 0x40Cu16, 16u16, "Fr"), (3, 0x409, 1, "Mono Light"), (3, 0x409, 16, "Mono")];
        let mut records = Vec::new();
        let mut texts: Vec<u8> = Vec::new();
        for (platform, language, id, s) in names {
            let raw: Vec<u8> = s.encode_utf16().flat_map(u16::to_be_bytes).collect();
            for v in [platform, 1, language, id, raw.len() as u16, texts.len() as u16] {
                records.extend(v.to_be_bytes());
            }
            texts.extend(raw);
        }
        let mut table: Vec<u8> = [0u16, names.len() as u16, (6 + records.len()) as u16].into_iter().flat_map(u16::to_be_bytes).collect();
        table.extend(records);
        table.extend(texts);
        assert_eq!(family_name(&table).as_deref(), Some("Mono"));
        assert_eq!(family_name(&table[..40]), None);
    }

    #[cfg(windows)]
    #[test]
    fn finds_the_fonts_windows_ships() {
        let found = fixed_width();
        assert!(found.iter().any(|f| f == "Consolas") && !found.iter().any(|f| f == "Arial"), "{found:?}");
    }
}
