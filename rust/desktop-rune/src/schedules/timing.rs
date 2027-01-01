//! What a schedule's timetable means (`lib/schedules.ts`): the dialog offers a few common ones and writes them as
//! cron; any other cron expression is shown and edited as is.

use rune_i18n::CivilDateTime;
use rune_kit::{DateValue, TimeValue};
use serde_json::{Map, Value, json};

use super::dates::{HOUR, Place, civil, iso, parse_iso};
use super::{Schedule, ScheduleRun};
use crate::app::Mode;

/// The agent the daemon runs when a schedule names none.
pub const DEFAULT_HARNESS: &str = "claude-code";

pub const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Repeat {
    Once,
    Hourly,
    Daily,
    #[default]
    Weekdays,
    Weekly,
    Custom,
}

pub const REPEATS: [(Repeat, &str, &str); 6] = [
    (Repeat::Once, "once", "Once"),
    (Repeat::Hourly, "hourly", "Every hour"),
    (Repeat::Daily, "daily", "Every day"),
    (Repeat::Weekdays, "weekdays", "Weekdays"),
    (Repeat::Weekly, "weekly", "Every week"),
    (Repeat::Custom, "custom", "Custom (cron)"),
];

/// The dialog's timetable fields. Times and dates are wall-clock values.
#[derive(Clone, Debug, PartialEq)]
pub struct Timing {
    pub repeat: Repeat,
    /// For once, daily, weekdays and weekly.
    pub time: Option<TimeValue>,
    /// For once.
    pub date: Option<DateValue>,
    /// 0 (Sunday) to 6, for weekly.
    pub weekday: u8,
    /// Past the hour, for hourly.
    pub minute: Option<u8>,
    /// For custom.
    pub cron: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Trigger {
    Cron(String),
    RunAt(i64),
}

fn day_and_time(wall: i64) -> (Option<DateValue>, Option<TimeValue>) {
    let c = civil(wall);
    (DateValue::new(c.year, c.month, c.day), TimeValue::hm(c.hour, c.minute))
}

fn next_hour(place: &Place, now: i64) -> i64 {
    place.wall(now).div_euclid(HOUR) * HOUR + HOUR
}

impl Timing {
    /// A new schedule's: every weekday at 09:00.
    pub fn new(place: &Place, now: i64) -> Self {
        let (date, _) = day_and_time(next_hour(place, now));
        Self { repeat: Repeat::Weekdays, time: TimeValue::hm(9, 0), date, weekday: 1, minute: Some(0), cron: "0 9 * * 1-5".into() }
    }

    /// Another repeat. Once keeps the date and time if they are still ahead, else starts at the next whole hour.
    pub fn with_repeat(&self, repeat: Repeat, place: &Place, now: i64) -> Self {
        let next = Self { repeat, ..self.clone() };
        if repeat != Repeat::Once || self.repeat == Repeat::Once || matches!(next.trigger(place), Ok(Trigger::RunAt(at)) if at > now) {
            return next;
        }
        let (date, time) = day_and_time(next_hour(place, now));
        Self { date, time, ..next }
    }

    /// The cron expression, or the time to run once; or why it is neither.
    pub fn trigger(&self, place: &Place) -> Result<Trigger, &'static str> {
        match self.repeat {
            Repeat::Custom => {
                let fields: Vec<&str> = self.cron.split_whitespace().collect();
                return if fields.len() == 5 { Ok(Trigger::Cron(fields.join(" "))) } else { Err("A cron expression has five fields: minute hour day month weekday.") };
            }
            Repeat::Hourly => {
                let minute = self.minute.filter(|m| *m < 60).ok_or("Pick a minute from 0 to 59.")?;
                return Ok(Trigger::Cron(format!("{minute} * * * *")));
            }
            _ => {}
        }
        let time = self.time.ok_or("Pick a time.")?;
        let days = match self.repeat {
            Repeat::Daily => "*".to_owned(),
            Repeat::Weekdays => "1-5".to_owned(),
            Repeat::Weekly => self.weekday.to_string(),
            _ => {
                let date = self.date.ok_or("Pick a date.")?;
                let wall = CivilDateTime::new(date.year(), date.month(), date.day(), time.hour(), time.minute(), 0).map_err(|_| "Pick a date.")?;
                return place.instant(wall).map(Trigger::RunAt).ok_or("Pick a date.");
            }
        };
        Ok(Trigger::Cron(format!("{} {} * * {days}", time.minute(), time.hour())))
    }

    /// A schedule's trigger as the dialog's fields: one of the common timetables, or custom.
    pub fn of(cron: Option<&str>, run_at: Option<&str>, place: &Place, now: i64) -> Self {
        let base = Self::new(place, now);
        if let Some(run_at) = run_at {
            let (date, time) = parse_iso(run_at).map_or((None, None), |at| day_and_time(place.wall(at)));
            return Self { repeat: Repeat::Once, date, time, ..base };
        }
        let cron = cron.unwrap_or_default().trim().to_owned();
        let custom = Self { repeat: Repeat::Custom, cron: cron.clone(), ..base };
        let number = |s: &str| s.parse::<u8>().ok().filter(|_| s.len() <= 2 && s.bytes().all(|b| b.is_ascii_digit()));
        let fields: Vec<&str> = cron.split_whitespace().collect();
        let [minute, hour, "*", "*", days] = fields[..] else { return custom };
        let Some(m) = number(minute) else { return custom };
        if (hour, days) == ("*", "*") {
            return Self { repeat: Repeat::Hourly, minute: Some(m), ..custom };
        }
        let Some(time) = number(hour).and_then(|h| TimeValue::hm(h, m)) else { return custom };
        let (repeat, weekday) = match (days, number(days)) {
            ("*", _) => (Repeat::Daily, custom.weekday),
            ("1-5", _) => (Repeat::Weekdays, custom.weekday),
            (_, Some(d)) if days.len() == 1 && d < 7 => (Repeat::Weekly, d),
            _ => return custom,
        };
        Self { repeat, weekday, time: Some(time), ..custom }
    }
}

/// When a schedule runs, in words. A cron expression with none comes back beside "Custom", to show as code.
pub fn describe(s: &Schedule, place: &Place, now: i64) -> (String, Option<String>) {
    if let Some(at) = &s.run_at {
        return (format!("Once, {}", parse_iso(at).map_or_else(|| at.clone(), |at| place.when(at, now))), None);
    }
    let t = Timing::of(s.cron.as_deref(), None, place, now);
    let at = t.time.map(|v| place.clock((i64::from(v.hour()) * 60 + i64::from(v.minute())) * 60_000)).unwrap_or_default();
    let words = match t.repeat {
        Repeat::Hourly => match t.minute {
            Some(m) if m > 0 => format!("Every hour at :{m:02}"),
            _ => "Every hour".into(),
        },
        Repeat::Daily => format!("Every day at {at}"),
        Repeat::Weekdays => format!("Weekdays at {at}"),
        Repeat::Weekly => format!("{}s at {at}", WEEKDAYS[usize::from(t.weekday)]),
        _ => return ("Custom".into(), s.cron.clone()),
    };
    (words, None)
}

/// Whether a one-off's time has passed: only a new time can turn it back on.
pub fn is_over(s: &Schedule, now: i64) -> bool {
    !s.enabled && s.run_at.as_deref().and_then(parse_iso).is_some_and(|at| at <= now)
}

/// What the lists say about a schedule's next run.
pub fn next_run(s: &Schedule, place: &Place, now: i64) -> String {
    if let Some(at) = s.next_run_at.as_deref().filter(|_| s.enabled).and_then(parse_iso) {
        return place.when(at, now);
    }
    match &s.last_run {
        Some(ScheduleRun { status, .. }) if is_over(s, now) => match status.as_str() {
            "skipped" => "Skipped",
            "failed" => "Failed",
            _ => "Done",
        },
        _ => "Off",
    }
    .into()
}

/// A bot's routine: each run is one of its background tasks.
pub fn is_routine(s: &Schedule) -> bool {
    s.kind.as_deref() == Some("bot")
}

/// Of plain chats, with no project. An older daemon does not say the kind.
pub fn is_plain(s: &Schedule) -> bool {
    s.kind.as_deref() == Some("chat") || (s.project_id.is_empty() && !is_routine(s))
}

/// The two modes never mix: each lists its own schedules, and a bot its routines.
pub fn mode_of(s: &Schedule) -> Mode {
    match () {
        _ if is_routine(s) => Mode::Bots,
        _ if is_plain(s) => Mode::Chat,
        _ => Mode::Code,
    }
}

/// What the dialog sends.
#[derive(Clone, Debug, PartialEq)]
pub struct Fields {
    pub name: Option<String>,
    pub prompt: String,
    pub harness: Option<String>,
    pub permission_mode: Option<String>,
    pub trigger: Trigger,
    pub timezone: String,
}

impl Fields {
    pub fn body(&self) -> Map<String, Value> {
        let mut out = Map::new();
        let mut put = |key: &str, value: Option<&str>| {
            if let Some(v) = value {
                out.insert(key.into(), json!(v));
            }
        };
        put("name", self.name.as_deref());
        put("prompt", Some(&self.prompt));
        put("harness", self.harness.as_deref());
        put("permissionMode", self.permission_mode.as_deref());
        put("timezone", Some(&self.timezone));
        match &self.trigger {
            Trigger::Cron(cron) => put("cron", Some(cron)),
            Trigger::RunAt(at) => put("runAt", Some(&iso(*at))),
        }
        out
    }

    /// Only what differs from the schedule, for `PATCH`.
    pub fn changes(&self, before: &Schedule) -> Map<String, Value> {
        let harness = before.harness.as_deref().filter(|h| !h.is_empty()).unwrap_or(DEFAULT_HARNESS);
        let mut out = self.body();
        out.retain(|key, value| {
            let now = value.as_str().unwrap_or_default();
            match key.as_str() {
                "name" => now != before.name,
                "prompt" => now != before.prompt,
                // One with no agent of its own runs the default, which is what the dialog shows.
                "harness" => now != harness,
                "permissionMode" => now != before.permission_mode.as_deref().unwrap_or_default(),
                "timezone" => now != before.timezone,
                "cron" => Some(now) != before.cron.as_deref(),
                _ => parse_iso(now) != before.run_at.as_deref().and_then(parse_iso),
            }
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place() -> Place {
        Place::new("Europe/Stockholm", "en-GB")
    }
    fn at(iso: &str) -> i64 {
        parse_iso(iso).unwrap()
    }
    /// Sunday 20 December 2026, 12:00 in Stockholm.
    fn now() -> i64 {
        at("2026-12-20T11:00:00Z")
    }
    fn timing(repeat: Repeat, time: (u8, u8)) -> Timing {
        Timing { repeat, time: TimeValue::hm(time.0, time.1), ..Timing::new(&place(), now()) }
    }
    fn cron(t: &Timing) -> String {
        match t.trigger(&place()) {
            Ok(Trigger::Cron(c)) => c,
            other => panic!("{other:?}"),
        }
    }
    fn schedule() -> Schedule {
        Schedule {
            id: "local:s1".into(),
            project_id: "local:orc".into(),
            name: "Triage".into(),
            prompt: "Triage the open PRs".into(),
            cron: Some("0 9 * * 1-5".into()),
            timezone: "Europe/Stockholm".into(),
            enabled: true,
            ..Schedule::default()
        }
    }

    #[test]
    fn each_mode_has_its_own_schedules() {
        let of = |kind: Option<&str>, project: &str| mode_of(&Schedule { kind: kind.map(Into::into), project_id: project.into(), ..Schedule::default() });
        assert_eq!([of(Some("code"), "local:a"), of(Some("chat"), ""), of(Some("bot"), ""), of(None, "")], [Mode::Code, Mode::Chat, Mode::Bots, Mode::Chat]);
    }

    #[test]
    fn common_timetables_are_cron_and_read_back() {
        let weekly = Timing { weekday: 0, ..timing(Repeat::Weekly, (17, 0)) };
        let hourly = Timing { minute: Some(45), ..timing(Repeat::Hourly, (9, 0)) };
        for (t, want) in [(timing(Repeat::Daily, (9, 30)), "30 9 * * *"), (timing(Repeat::Weekdays, (8, 5)), "5 8 * * 1-5"), (weekly, "0 17 * * 0"), (hourly, "45 * * * *")] {
            assert_eq!(cron(&t), want);
            let back = Timing::of(Some(want), None, &place(), now());
            assert_eq!((back.repeat, cron(&back).as_str()), (t.repeat, want));
        }
        assert_eq!(cron(&Timing { cron: "  */10   *  * * * ".into(), ..timing(Repeat::Custom, (9, 0)) }), "*/10 * * * *");
    }

    #[test]
    fn a_local_date_and_time_is_one_instant() {
        let t = Timing { date: DateValue::new(2026, 12, 21), ..timing(Repeat::Once, (15, 0)) };
        assert_eq!(t.trigger(&place()), Ok(Trigger::RunAt(at("2026-12-21T14:00:00Z"))));
        let back = Timing::of(None, Some("2026-12-21T14:00:00Z"), &place(), now());
        assert_eq!((back.repeat, back.date, back.time), (t.repeat, t.date, t.time));
    }

    #[test]
    fn says_what_is_missing() {
        let bad = [
            Timing { time: None, ..timing(Repeat::Daily, (9, 0)) },
            Timing { date: None, ..timing(Repeat::Once, (9, 0)) },
            Timing { minute: Some(60), ..timing(Repeat::Hourly, (9, 0)) },
            Timing { cron: "0 9 * *".into(), ..timing(Repeat::Custom, (9, 0)) },
        ];
        assert!(bad.iter().all(|t| t.trigger(&place()).is_err()));
    }

    #[test]
    fn once_starts_at_the_next_whole_hour_unless_its_time_is_ahead() {
        let shown = |t: Timing| (t.date.unwrap().day(), t.time.unwrap().hour(), t.time.unwrap().minute());
        assert_eq!(shown(Timing::new(&place(), now()).with_repeat(Repeat::Once, &place(), now())), (20, 13, 0));
        assert_eq!(shown(timing(Repeat::Daily, (23, 10)).with_repeat(Repeat::Once, &place(), at("2026-12-20T22:30:00Z"))), (21, 0, 0));
        assert_eq!(shown(timing(Repeat::Daily, (15, 30)).with_repeat(Repeat::Once, &place(), now())), (20, 15, 30));
        assert_eq!(timing(Repeat::Weekdays, (8, 0)).with_repeat(Repeat::Daily, &place(), now()), timing(Repeat::Daily, (8, 0)));
    }

    #[test]
    fn other_expressions_stay_custom() {
        for c in ["*/5 * * * *", "0 9 1 * *", "0 9 * * 1,3", "0 9-17 * * *", "0 0 0 9 * * *"] {
            let t = Timing::of(Some(c), None, &place(), now());
            assert_eq!((t.repeat, t.cron.as_str()), (Repeat::Custom, c));
        }
    }

    #[test]
    fn describes_timetables_in_words() {
        let words = |c: &str| describe(&Schedule { cron: Some(c.into()), ..Schedule::default() }, &place(), now());
        for (c, want) in [("0 9 * * 1-5", "Weekdays at 09:00"), ("30 18 * * *", "Every day at 18:30"), ("0 10 * * 1", "Mondays at 10:00"), ("0 * * * *", "Every hour"), ("5 * * * *", "Every hour at :05")] {
            assert_eq!(words(c), (want.to_owned(), None));
        }
        assert_eq!(words("*/5 * * * *"), ("Custom".to_owned(), Some("*/5 * * * *".to_owned())));
        let once = Schedule { run_at: Some("2026-12-21T14:00:00Z".into()), ..Schedule::default() };
        assert_eq!(describe(&once, &place(), now()).0, "Once, Tomorrow 15:00");
    }

    #[test]
    fn says_when_it_runs_next_or_how_it_ended() {
        let label = |s: &Schedule| next_run(s, &place(), now());
        let run = |status: &str| Some(ScheduleRun { status: status.into(), ..ScheduleRun::default() });
        assert_eq!(label(&Schedule { next_run_at: Some("2026-12-21T08:00:00Z".into()), ..schedule() }), "Tomorrow 09:00");
        assert_eq!(label(&Schedule { enabled: false, last_run: run("skipped"), ..schedule() }), "Off");
        for (status, want) in [("started", "Done"), ("skipped", "Skipped"), ("failed", "Failed")] {
            let over = Schedule { cron: None, run_at: Some("2026-12-20T11:00:00Z".into()), enabled: false, last_run: run(status), ..schedule() };
            assert_eq!(label(&over), want);
        }
        // Paused, and once run by hand: not over.
        let paused = Schedule { cron: None, run_at: Some("2026-12-22T08:00:00Z".into()), enabled: false, last_run: run("started"), ..schedule() };
        assert_eq!(label(&paused), "Off");
    }

    #[test]
    fn sends_only_what_changed() {
        let same = Fields {
            name: Some("Triage".into()),
            prompt: "Triage the open PRs".into(),
            harness: Some("claude-code".into()),
            permission_mode: Some(String::new()),
            trigger: Trigger::Cron("0 9 * * 1-5".into()),
            timezone: "Europe/Stockholm".into(),
        };
        // The defaults the dialog shows are not written into a schedule that left them unset.
        assert!(same.changes(&schedule()).is_empty());
        assert!(Fields { name: None, ..same.clone() }.changes(&schedule()).is_empty());
        let other = Fields { name: Some("Morning".into()), harness: Some("grok".into()), permission_mode: Some("default".into()), ..same.clone() };
        assert_eq!(Value::Object(other.changes(&schedule())), json!({ "name": "Morning", "harness": "grok", "permissionMode": "default" }));
        let once = Fields { trigger: Trigger::RunAt(at("2026-12-22T08:00:00Z")), ..same };
        assert_eq!(Value::Object(once.changes(&schedule())), json!({ "runAt": "2026-12-22T08:00:00.000Z" }));
        let already = Schedule { cron: None, run_at: Some("2026-12-22T08:00:00Z".into()), ..schedule() };
        assert!(once.changes(&already).is_empty());
    }
}
