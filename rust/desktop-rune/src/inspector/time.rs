//! The daemon's timestamps in the reader's words.

use rune::LocalTime;

/// An RFC 3339 time as epoch milliseconds.
pub fn parse_ms(iso: &str) -> Option<i64> {
    if !iso.is_ascii() {
        return None;
    }
    let number = |from: usize, len: usize| iso.get(from..from + len)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 2)?, number(8, 2)?);
    let clock = (number(11, 2)? * 60 + number(14, 2)?) * 60 + number(17, 2)?;
    let rest = iso.get(19..)?;
    let digits = rest.strip_prefix('.').map_or(0, |r| r.bytes().take_while(u8::is_ascii_digit).count());
    let millis = if digits == 0 { 0 } else { format!("{:0<3.3}", &rest[1..=digits]).parse().ok()? };
    let zone = &rest[if digits == 0 { 0 } else { digits + 1 }..];
    let offset = match zone.as_bytes() {
        [b'Z' | b'z'] => 0,
        [sign @ (b'+' | b'-'), ..] if zone.len() == 6 => {
            let minutes = zone[1..3].parse::<i64>().ok()? * 60 + zone[4..6].parse::<i64>().ok()?;
            if *sign == b'-' { -minutes } else { minutes }
        }
        _ => return None,
    };
    // Days from civil, with the year starting in March.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let of_era = y.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some(((days * 86_400 + clock) - offset * 60) * 1000 + millis)
}

/// 4s, 2m 05s, 1h 12m.
pub fn duration(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    match (s, s / 60) {
        (0..60, _) => format!("{s}s"),
        (_, m @ 0..60) => format!("{m}m {:02}s", s % 60),
        (_, m) => format!("{}h {:02}m", m / 60, m % 60),
    }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// A clock time: 14:05 today, else with the day.
pub fn clock(iso: &str, now: i64) -> String {
    let Some(ms) = parse_ms(iso) else { return String::new() };
    clock_of(LocalTime::at(ms), LocalTime::at(now))
}

fn clock_of(at: LocalTime, now: LocalTime) -> String {
    let time = format!("{:02}:{:02}", at.hour, at.minute);
    if (at.year, at.month, at.day) == (now.year, now.month, now.day) { time } else { format!("{} {} {time}", MONTHS[at.month as usize - 1], at.day) }
}

/// When a chat marked done ends: "in 11 h 40 min", "in 5 min", or "within a minute" once due.
pub fn ends_in(iso: &str, now: i64) -> String {
    let minutes = parse_ms(iso).map_or(0, |at| (at - now + 59_999).div_euclid(60_000));
    match (minutes / 60, minutes % 60) {
        _ if minutes <= 1 => "within a minute".into(),
        (0, m) => format!("in {m} min"),
        (h, 0) => format!("in {h} h"),
        (h, m) => format!("in {h} h {m} min"),
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_daemons_times() {
        assert_eq!(parse_ms("1970-01-02T00:00:01.5Z"), Some(86_401_500));
        assert_eq!(parse_ms("2024-02-29T12:00:00.123456789+02:00"), Some(1_709_200_800_123));
        assert_eq!(parse_ms("2000-03-01T00:00:00-01:30"), Some(951_874_200_000));
        assert!(["", "yesterday", "2024-02-29", "2024-02-29T12:00:00"].iter().all(|s| parse_ms(s).is_none()));
    }

    #[test]
    fn words_times_for_a_reader() {
        assert_eq!([4_900, 125_000, 4_320_000, -5].map(duration), ["4s", "2m 05s", "1h 12m", "0s"]);
        let at = |ms| LocalTime::at_offset(ms, 0);
        assert_eq!(clock_of(at(50_700_000), at(1000)), "14:05");
        assert_eq!(clock_of(at(50_700_000), at(90_000_000)), "Jan 1 14:05");
        let end = "1970-01-01T11:40:00Z";
        assert_eq!([0, 41_700_000, 41_990_000, 50_000_000].map(|now| ends_in(end, now)), ["in 11 h 40 min", "in 5 min", "within a minute", "within a minute"]);
    }
}
