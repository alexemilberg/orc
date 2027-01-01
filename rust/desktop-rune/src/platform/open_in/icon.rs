//! An installed app's own icon (`main/native-app-icon.ts`). On Windows it is read out of the program file; on
//! macOS the bundle's icon is converted. Elsewhere the app's kind gets a glyph.

use std::ops::Range;

/// Pixels: width, height and straight RGBA.
pub type Rgba = (u32, u32, Vec<u8>);

/// Enough for 16 points on a screen at three times the density.
const SIZE: u32 = 48;

/// Blocks: call it off the UI thread.
pub fn read(path: &str) -> Option<Rgba> {
    if cfg!(target_os = "macos") {
        return read_bundle(path);
    }
    if !path.to_lowercase().ends_with(".exe") {
        return None;
    }
    // Not the whole file: an editor's program can be 200 MB.
    let mut file = std::fs::File::open(path).ok()?;
    let mut at = |range: Range<u64>| {
        use std::io::{Read, Seek, SeekFrom};
        let len = usize::try_from(range.end.checked_sub(range.start)?).ok().filter(|n| *n <= 64 << 20)?;
        let mut bytes = vec![0; len];
        file.seek(SeekFrom::Start(range.start)).ok()?;
        file.read_exact(&mut bytes).ok()?;
        Some(bytes)
    };
    from_program(&mut at)
}

fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?)))
}

fn u32_at(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// The first icon in a Windows program (PE file), read piece by piece with `at`.
fn from_program(at: &mut dyn FnMut(Range<u64>) -> Option<Vec<u8>>) -> Option<Rgba> {
    let head = at(0..64)?;
    let pe = u32_at(&head, 0x3c)? as u64;
    let coff = at(pe..pe + 24)?;
    if &head[..2] != b"MZ" || &coff[..4] != b"PE\0\0" {
        return None;
    }
    let (sections, optional) = (u16_at(&coff, 6)? as u64, u16_at(&coff, 20)? as u64);
    let table = at(pe + 24 + optional..pe + 24 + optional + sections * 40)?;
    let rsrc = table.as_chunks::<40>().0.iter().find(|s| s.starts_with(b".rsrc\0"))?;
    let (base, size, start) = (u32_at(rsrc, 12)?, u32_at(rsrc, 16)?, u32_at(rsrc, 20)? as u64);
    let section = at(start..start + size as u64)?;
    let section = Resources { bytes: &section, base };

    const GROUP_ICON: usize = 14;
    const ICON: usize = 3;
    let group = section.first(section.child(0, GROUP_ICON)?)?;
    let count = u16_at(group, 4)?;
    let mut images: Vec<(u32, usize)> = (0..count)
        .filter_map(|i| {
            let e = group.get(6 + i * 14..6 + i * 14 + 14)?;
            let width = if e[0] == 0 { 256 } else { u32::from(e[0]) };
            (u16_at(e, 6)? == 32).then_some((width, u16_at(e, 12)?))
        })
        .collect();
    // The smallest that is large enough, else the largest.
    images.sort_by_key(|(w, _)| if *w >= SIZE { (0, *w) } else { (1, 256 - *w) });
    let icons = section.child(0, ICON)?;
    images.iter().find_map(|(_, id)| decode(section.first(section.child(icons, *id)?)?))
}

struct Resources<'a> {
    bytes: &'a [u8],
    /// Where the section is once loaded; its data entries point there.
    base: usize,
}

/// Marks an entry that leads to another directory.
const SUBDIR: usize = 0x8000_0000;

impl<'a> Resources<'a> {
    /// A directory's entries: their ids and where they lead.
    fn entries(&self, dir: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
        let count = u16_at(self.bytes, dir + 12).unwrap_or(0) + u16_at(self.bytes, dir + 14).unwrap_or(0);
        (0..count).map_while(move |i| Some((u32_at(self.bytes, dir + 16 + i * 8)?, u32_at(self.bytes, dir + 20 + i * 8)?)))
    }

    fn child(&self, dir: usize, id: usize) -> Option<usize> {
        self.entries(dir).find(|(i, to)| *i == id && to & SUBDIR != 0).map(|(_, to)| to & !SUBDIR)
    }

    /// The data the first entries lead to, through names and languages.
    fn first(&self, mut dir: usize) -> Option<&'a [u8]> {
        for _ in 0..3 {
            let (_, to) = self.entries(dir).next()?;
            if to & SUBDIR == 0 {
                let start = u32_at(self.bytes, to)?.checked_sub(self.base)?;
                return self.bytes.get(start..start.checked_add(u32_at(self.bytes, to + 4)?)?);
            }
            dir = to & !SUBDIR;
        }
        None
    }
}

/// An icon image: a PNG, or a bitmap from the bottom up with its transparency.
fn decode(image: &[u8]) -> Option<Rgba> {
    if image.starts_with(b"\x89PNG") {
        return decode_png(image);
    }
    let (header, width) = (u32_at(image, 0)?, u32_at(image, 4)?);
    // The height counts the image and its mask.
    let height = u32_at(image, 8)? / 2;
    if u16_at(image, 14)? != 32 || u32_at(image, 16)? != 0 || !(1..=256).contains(&width) || !(1..=256).contains(&height) {
        return None;
    }
    let pixels = image.get(header..header + width * height * 4)?;
    let rgba = pixels.chunks_exact(width * 4).rev().flat_map(|line| line.as_chunks::<4>().0).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
    Some((width as u32, height as u32, rgba))
}

fn decode_png(bytes: &[u8]) -> Option<Rgba> {
    rune::raster_rgba_contain(bytes, SIZE, SIZE, rune::ImageLimits::default()).ok()
}

fn read_bundle(app: &str) -> Option<Rgba> {
    use std::process::Command;
    let resources = std::path::Path::new(app).join("Contents").join("Resources").canonicalize().ok()?;
    let plist = resources.parent()?.join("Info.plist");
    let named = Command::new("/usr/bin/plutil").args(["-extract", "CFBundleIconFile", "raw", "-o", "-"]).arg(plist).output().ok()?;
    let name = String::from_utf8(named.stdout).ok()?;
    let name = name.trim();
    let file = if name.contains('.') { name.to_owned() } else { format!("{name}.icns") };
    // Another program's file names it: it must stay inside the bundle.
    let icon = resources.join(file).canonicalize().ok().filter(|p| p.starts_with(&resources) && p.is_file())?;
    let dir = crate::prefs::app_dir().join("app-icons");
    std::fs::create_dir_all(&dir).ok()?;
    let out = dir.join(format!("{}.png", crate::platform::random_hex(8)));
    Command::new("/usr/bin/sips").args(["-s", "format", "png", "-Z", "64"]).arg(icon).arg("--out").arg(&out).output().ok()?;
    let png = std::fs::read(&out);
    std::fs::remove_file(&out).ok();
    decode_png(&png.ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bitmap_reads_from_the_bottom_up_as_rgba() {
        let mut image = vec![0u8; 40];
        image[0] = 40;
        image[4] = 1;
        image[8] = 4;
        image[14] = 32;
        image.extend([1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(decode(&image), Some((1, 2, vec![7, 6, 5, 8, 3, 2, 1, 4])));
        image.truncate(44);
        assert_eq!(decode(&image), None);
    }

    #[cfg(windows)]
    #[test]
    fn reads_explorers_icon_and_nothing_from_a_text_file() {
        let explorer = format!("{}\\explorer.exe", std::env::var("SystemRoot").unwrap());
        let (w, h, rgba) = read(&explorer).expect("an icon");
        assert!(w >= 32 && rgba.len() == (w * h * 4) as usize && rgba.chunks(4).any(|p| p[3] == 255));
        assert!(read(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).is_none());
        assert!(from_program(&mut |r| Some(vec![0xff; (r.end - r.start) as usize])).is_none());
    }
}
