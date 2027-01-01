//! The computer's time zone and regional format, read once at start: asking Windows takes a program of its own.

use std::sync::OnceLock;

#[derive(Default)]
struct Region {
    zone: String,
    locale: Option<String>,
}

static REGION: OnceLock<Region> = OnceLock::new();

/// Reads them in the background.
pub fn prepare() {
    std::thread::spawn(|| REGION.set(read()));
}

/// `Europe/Stockholm`.
pub fn time_zone() -> String {
    REGION.get().map_or_else(|| "UTC".into(), |r| r.zone.clone())
}

/// The format dates and numbers are written in, which may differ from the language: `en-SE`.
pub fn locale() -> Option<String> {
    REGION.get()?.locale.clone()
}

fn read() -> Region {
    let zone = jiff::tz::TimeZone::system().iana_name().unwrap_or("UTC").to_owned();
    if cfg!(windows) {
        let mut query = std::process::Command::new("reg");
        query.args(["query", r"HKCU\Control Panel\International", "/s"]);
        let out = super::hide_console(&mut query).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        let country = registry_value(&out, "Name").unwrap_or_default();
        return Region { zone: in_country(&zone, country).unwrap_or(&zone).to_owned(), locale: registry_value(&out, "LocaleName").map(str::to_owned) };
    }
    let locale = ["LC_ALL", "LC_TIME", "LANG"].iter().find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()));
    Region { zone, locale: locale.as_deref().and_then(posix_locale) }
}

/// A string in `reg query`'s answer.
fn registry_value<'a>(out: &'a str, name: &str) -> Option<&'a str> {
    out.lines().find_map(|l| l.trim().strip_prefix(name)?.trim_start().strip_prefix("REG_SZ")).map(str::trim).filter(|v| !v.is_empty())
}

/// `sv_SE.UTF-8` as `sv-SE`.
fn posix_locale(raw: &str) -> Option<String> {
    let name = raw.split(['.', '@']).next().unwrap_or_default().replace('_', "-");
    (!matches!(name.as_str(), "" | "C" | "POSIX")).then_some(name)
}

/// Windows names a zone after one of its cities; this is the country's own (Unicode CLDR, `windowsZones`).
fn in_country(zone: &str, country: &str) -> Option<&'static str> {
    let cities: &[(&str, &str)] = match zone {
        "Europe/Berlin" => &[
            ("AD", "Europe/Andorra"),
            ("AT", "Europe/Vienna"),
            ("CH", "Europe/Zurich"),
            ("GI", "Europe/Gibraltar"),
            ("IT", "Europe/Rome"),
            ("LI", "Europe/Vaduz"),
            ("LU", "Europe/Luxembourg"),
            ("MC", "Europe/Monaco"),
            ("MT", "Europe/Malta"),
            ("NL", "Europe/Amsterdam"),
            ("NO", "Europe/Oslo"),
            ("SE", "Europe/Stockholm"),
            ("SM", "Europe/San_Marino"),
            ("VA", "Europe/Vatican"),
        ],
        "Europe/Paris" => &[("BE", "Europe/Brussels"), ("DK", "Europe/Copenhagen"), ("ES", "Europe/Madrid")],
        "Europe/London" => &[("IE", "Europe/Dublin"), ("PT", "Europe/Lisbon")],
        "Europe/Budapest" => &[("CZ", "Europe/Prague"), ("RS", "Europe/Belgrade"), ("SI", "Europe/Ljubljana"), ("SK", "Europe/Bratislava")],
        "Europe/Warsaw" => &[("BA", "Europe/Sarajevo"), ("HR", "Europe/Zagreb"), ("MK", "Europe/Skopje")],
        "Europe/Kiev" | "Europe/Kyiv" => {
            &[("BG", "Europe/Sofia"), ("EE", "Europe/Tallinn"), ("FI", "Europe/Helsinki"), ("LT", "Europe/Vilnius"), ("LV", "Europe/Riga")]
        }
        "Europe/Bucharest" => &[("CY", "Asia/Nicosia"), ("GR", "Europe/Athens")],
        _ => &[],
    };
    cities.iter().find(|(c, _)| *c == country).map(|(_, city)| *city)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_registry_and_names_the_countrys_zone() {
        let out = "\r\nHKEY_CURRENT_USER\\Control Panel\\International\r\n    Locale    REG_SZ    0000041D\r\n    LocaleName    REG_SZ    en-SE\r\n\r\nHKEY_CURRENT_USER\\Control Panel\\International\\Geo\r\n    Nation    REG_SZ    221\r\n    Name    REG_SZ    SE\r\n";
        assert_eq!((registry_value(out, "LocaleName"), registry_value(out, "Name")), (Some("en-SE"), Some("SE")));
        assert_eq!(in_country("Europe/Berlin", "SE"), Some("Europe/Stockholm"));
        assert_eq!(in_country("Europe/Berlin", "DE"), None);
        assert_eq!(posix_locale("sv_SE.UTF-8").as_deref(), Some("sv-SE"));
        assert_eq!(posix_locale("C.UTF-8"), None);
    }
}
