//! The daemon's timestamps (RFC 3339), read and written.

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Days since 1970-01-01 of a date in the Gregorian calendar.
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Milliseconds since 1970; None when it is not a time.
pub fn parse(s: &str) -> Option<i64> {
    let num = |from: usize, to: usize| s.get(from..to)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, sec) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return None;
    }
    let mut rest = s.get(19..)?;
    let mut ms = 0;
    if let Some(fraction) = rest.strip_prefix('.') {
        let end = fraction.find(|c: char| !c.is_ascii_digit()).unwrap_or(fraction.len());
        ms = format!("{:0<3}", &fraction[..end]).get(..3)?.parse().ok()?;
        rest = &fraction[end..];
    }
    let offset = match rest.as_bytes().first()? {
        b'Z' => 0,
        sign @ (b'+' | b'-') => {
            let minutes = rest.get(1..3)?.parse::<i64>().ok()? * 60 + rest.get(4..6)?.parse::<i64>().ok()?;
            if *sign == b'-' { -minutes } else { minutes }
        }
        _ => return None,
    };
    Some((((days(y, mo, d) * 24 + h) * 60 + mi - offset) * 60 + sec) * 1000 + ms)
}

/// As JavaScript's `toISOString` writes it.
pub fn iso(ms: i64) -> String {
    let (day, in_day) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    let (s, ms) = (in_day / 1000, in_day % 1000);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{ms:03}Z", s / 3600, s / 60 % 60, s % 60)
}

/// When a chat marked done ends: "in 11 h 40 min", "in 5 min", or "within a minute" once due.
pub fn ends_at_label(ends_at: &str, now: i64) -> String {
    let minutes = parse(ends_at).map_or(0, |t| (t - now + 59_999).div_euclid(60_000));
    match (minutes / 60, minutes % 60) {
        _ if minutes <= 1 => "within a minute".into(),
        (0, m) => format!("in {m} min"),
        (h, 0) => format!("in {h} h"),
        (h, m) => format!("in {h} h {m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_back_as_written() {
        assert_eq!(parse("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse("2026-12-19T12:30:00.5+02:00"), parse("2026-12-19T10:30:00.500Z"));
        assert_eq!(iso(parse("2024-02-29T23:59:58.007123Z").unwrap()), "2024-02-29T23:59:58.007Z");
        assert_eq!(iso(parse("2026-12-31T01:02:03Z").unwrap()), "2026-12-31T01:02:03.000Z");
        assert_eq!((parse("t"), parse(""), parse("2026-13-01T00:00:00Z")), (None, None, None));
    }

    #[test]
    fn says_how_long_until_a_chat_ends() {
        let now = parse("2026-12-19T00:00:00Z").unwrap();
        let label = |s| ends_at_label(s, now);
        assert_eq!(label("2026-12-19T11:39:30Z"), "in 11 h 40 min");
        assert_eq!(label("2026-12-19T12:00:00Z"), "in 12 h");
        assert_eq!(label("2026-12-19T00:05:00Z"), "in 5 min");
        assert_eq!(label("2026-12-18T00:00:00Z"), "within a minute");
        assert_eq!(label("?"), "within a minute");
    }
}
