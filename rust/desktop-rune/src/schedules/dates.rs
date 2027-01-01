//! Instants, the computer's wall clock, and dates and times in the user's regional format.
//! Instants and wall clocks are both milliseconds since 1970; a wall clock is read as if it were UTC.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::SystemTime;

use rune_i18n::{CivilDateTime, DateSkeleton, Disambiguation, IanaTimeZone, LocaleFormats, TimeZone};

use crate::platform;

pub const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

pub fn now() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

pub fn parse_iso(iso: &str) -> Option<i64> {
    let at = CivilDateTime::parse_rfc3339(iso).ok()?;
    Some(at.to_unix_secs().ok()? * 1000 + i64::from(at.nanosecond / 1_000_000))
}

pub fn iso(ms: i64) -> String {
    let c = civil(ms);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", c.year, c.month, c.day, c.hour, c.minute, c.second, ms.rem_euclid(1000))
}

pub fn civil(wall: i64) -> CivilDateTime {
    CivilDateTime::from_unix_timestamp(wall.div_euclid(1000), 0).or_else(|_| CivilDateTime::from_unix_timestamp(0, 0)).expect("1970 is a year")
}

/// A time zone and a regional format.
pub struct Place {
    zone: IanaTimeZone,
    formats: LocaleFormats,
}

impl Place {
    pub fn new(zone: &str, locale: &str) -> Self {
        let zone = IanaTimeZone::parse(zone).or_else(|_| IanaTimeZone::parse("UTC")).expect("UTC is always known");
        Self { zone, formats: LocaleFormats::new(locale) }
    }

    /// This computer's, kept until either changes.
    pub fn here() -> Rc<Self> {
        thread_local!(static LAST: RefCell<Option<(String, String, Rc<Place>)>> = const { RefCell::new(None) });
        let (zone, locale) = (platform::time_zone(), locale());
        LAST.with_borrow_mut(|last| match last {
            Some((z, l, place)) if *z == zone && *l == locale => place.clone(),
            _ => {
                let place = Rc::new(Self::new(&zone, &locale));
                *last = Some((zone, locale, place.clone()));
                place
            }
        })
    }

    pub fn wall(&self, instant: i64) -> i64 {
        instant + i64::from(self.zone.offset_secs_at_ms(instant).unwrap_or(0)) * 1000
    }

    /// None for a date there is no such day of.
    pub fn instant(&self, wall: CivilDateTime) -> Option<i64> {
        self.zone.to_epoch_ms(wall, Disambiguation::Compatible).ok()
    }

    /// Two-digit hours, as the Electron app asks for: "09:00", "09:00 AM".
    pub fn clock(&self, wall: i64) -> String {
        let time = self.formats.time(wall, DateSkeleton::Jm, TimeZone::Utc);
        let digits = time.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).count();
        match time.find(|c: char| c.is_ascii_digit()) {
            Some(at) if digits == 1 => format!("{}0{}", &time[..at], &time[at..]),
            _ => time,
        }
    }

    fn date(&self, wall: i64, skeleton: DateSkeleton) -> String {
        self.formats.date(wall, skeleton, TimeZone::Utc)
    }

    fn weekday(&self, wall: i64) -> String {
        // 1 January 1970 was a Thursday; the names start on Sunday.
        let day = (wall.div_euclid(DAY) + 4).rem_euclid(7) as usize;
        self.formats.weekday_names(rune_i18n::NameWidth::Abbreviated)[day].clone()
    }

    /// A time near `now`, compactly: "Today 09:00", "Tomorrow 09:00", "Mon 09:00" within the week ahead,
    /// else "Mon 21 Dec, 09:00", with the year when it is not this one.
    pub fn when(&self, instant: i64, now: i64) -> String {
        let (at, now) = (self.wall(instant), self.wall(now));
        let time = self.clock(at);
        match at.div_euclid(DAY) - now.div_euclid(DAY) {
            0 => return format!("Today {time}"),
            1 => return format!("Tomorrow {time}"),
            2..=6 => return format!("{} {time}", self.weekday(at)),
            _ => {}
        }
        let mut date = self.date(at, DateSkeleton::MMMEd);
        if civil(at).year != civil(now).year {
            date = date.replace(&self.date(at, DateSkeleton::MMMd), &self.date(at, DateSkeleton::YMMMd));
        }
        if self.formats_british() {
            date = date.replacen(", ", " ", 1);
        }
        format!("{date}, {time}")
    }

    /// Browsers write "Wed 30 Dec" there, with no comma.
    fn formats_british(&self) -> bool {
        self.date(0, DateSkeleton::MMMEd) == "Thu, 1 Jan"
    }

    /// The whole date and time, as `toLocaleString` gives it.
    pub fn full(&self, instant: i64) -> String {
        let at = self.wall(instant);
        let (date, time) = (self.date(at, DateSkeleton::YMd), self.formats.time(at, DateSkeleton::Jms, TimeZone::Utc));
        if locale().starts_with("sv") { format!("{date} {time}") } else { format!("{date}, {time}") }
    }
}

pub fn locale() -> String {
    platform::locale().unwrap_or_else(|| "en-US".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = "2026-12-20T11:00:00Z"; // Sunday, 12:00 in Stockholm

    fn when(locale: &str, iso: &str) -> String {
        Place::new("Europe/Stockholm", locale).when(parse_iso(iso).unwrap(), parse_iso(NOW).unwrap())
    }

    #[test]
    fn is_compact_near_now() {
        assert_eq!(when("en-GB", "2026-12-20T17:00:00Z"), "Today 18:00");
        assert_eq!(when("en-GB", "2026-12-21T08:00:00Z"), "Tomorrow 09:00");
        assert_eq!(when("en-GB", "2026-12-25T08:00:00Z"), "Fri 09:00");
        assert_eq!(when("en-US", "2026-12-21T08:00:00Z").replace('\u{202f}', " "), "Tomorrow 09:00 AM");
    }

    #[test]
    fn gives_the_date_further_out_and_the_year_only_when_it_differs() {
        assert_eq!(when("en-GB", "2026-12-30T08:00:00Z"), "Wed 30 Dec, 09:00");
        assert_eq!(when("en-GB", "2027-01-30T08:00:00Z"), "Sat 30 Jan 2027, 09:00");
        assert_eq!(when("en-US", "2027-01-30T08:00:00Z").replace('\u{202f}', " "), "Sat, Jan 30, 2027, 09:00 AM");
    }

    #[test]
    fn instants_read_back() {
        assert_eq!(iso(parse_iso("2026-12-21T15:00:00.250+01:00").unwrap()), "2026-12-21T14:00:00.250Z");
        assert_eq!(parse_iso("soon"), None);
    }
}
