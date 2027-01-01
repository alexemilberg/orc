//! The agents' usage limits (`lib/usage-limits.ts`, `useUsage`): what to show, and reading it every minute.

use std::time::{Duration, Instant};

use rune::{LocalTime, Tx};
use serde::Deserialize;

use super::chats::time_ms;
use crate::app::App;

const POLL: Duration = Duration::from_secs(60);

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Window {
    /// `five_hour`, `seven_day`, `seven_day_opus` or `model:<name>`.
    pub id: String,
    pub label: String,
    /// 0–100.
    pub used_percent: f64,
    pub resets_at: Option<String>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Limits {
    windows: Vec<Window>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Account {
    provider: String,
    device: bool,
    signed_in: bool,
    plan: Option<String>,
    limits: Option<Limits>,
    /// Why the limits are missing or old.
    problem: Option<String>,
    problem_kind: Option<String>,
}

#[derive(Default)]
pub struct Usage {
    /// The daemon it was read from.
    daemon: Option<String>,
    pub accounts: Option<Vec<Account>>,
    pub error: Option<String>,
    pub refreshing: bool,
    asked: Option<Instant>,
}

/// Reads the limits on the first daemon that is up, this computer's when it runs; again once a minute has passed.
pub fn keep_current(app: &mut App) {
    let first = app.data.daemons().iter().find(|d| d.state.is_ready()).map(|d| d.id.clone());
    if app.sidebar.usage.daemon != first {
        app.sidebar.usage = Usage { daemon: first, ..Usage::default() };
    }
    let u = &app.sidebar.usage;
    if u.daemon.is_some() && app.sidebar.visible && super::on_screen(app) && u.asked.is_none_or(|at| at.elapsed() >= POLL) {
        load(app, false);
    }
}

/// `refresh` asks the agents again rather than taking the daemon's last answer.
pub fn load(app: &mut App, refresh: bool) {
    let Some(daemon) = app.sidebar.usage.daemon.clone() else { return };
    app.sidebar.usage.asked = Some(Instant::now());
    app.sidebar.usage.refreshing |= refresh;
    let own = daemon.clone();
    app.spawn(
        move |api| {
            #[derive(Deserialize)]
            struct Answer {
                accounts: Vec<Account>,
            }
            let path = if refresh { "/api/v1/agents/accounts?refresh=true" } else { "/api/v1/agents/accounts" };
            api.read::<Answer>(&daemon, "GET", path, None)
        },
        move |app, res, _: &mut Tx| {
            let u = &mut app.sidebar.usage;
            if u.daemon.as_ref() != Some(&own) {
                return;
            }
            if refresh {
                u.refreshing = false;
            }
            match res {
                Ok(a) => (u.accounts, u.error) = (Some(a.accounts.into_iter().filter(|a| a.device).collect()), None),
                Err(e) => u.error = Some(e.message),
            }
        },
    );
}

/// How a limit reads: amber from 75%, red once it is used up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Severity {
    Normal,
    Warn,
    Critical,
}

pub fn severity(used: f64) -> Severity {
    match used {
        u if u >= 100.0 => Severity::Critical,
        u if u >= 75.0 => Severity::Warn,
        _ => Severity::Normal,
    }
}

/// A whole percent. A sliver above zero shows as 1%, not 0%.
pub fn percent(used: f64) -> u32 {
    let used = used.clamp(0.0, 100.0);
    if used > 0.0 && used < 1.0 { 1 } else { used.round() as u32 }
}

/// Time left: "4h 46m", "1d 9h", "12m"; None once it has passed.
pub fn countdown(resets_at: Option<&str>, now: i64) -> Option<String> {
    let left = time_ms(resets_at?)? - now;
    if left <= 0 {
        return None;
    }
    let minutes = (left + 59_999) / 60_000;
    let (days, hours) = (minutes / 1440, minutes % 1440 / 60);
    Some(match (days, hours) {
        (0, 0) => format!("{minutes}m"),
        (0, h) => format!("{h}h {}m", minutes % 60),
        (d, h) => format!("{d}d {h}h"),
    })
}

/// The reset as a local day and time: "today 19:10", "Tue 19:10".
pub fn reset_time(resets_at: &str, now: i64) -> Option<String> {
    let ms = time_ms(resets_at)?;
    let (at, today) = (LocalTime::at(ms), LocalTime::at(now));
    let day = if (at.year, at.month, at.day) == (today.year, today.month, today.day) {
        "today"
    } else {
        // 1970-01-01 was a Thursday.
        let days = (ms / 1000 + i64::from(at.offset)).div_euclid(86_400);
        ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][days.rem_euclid(7) as usize]
    };
    Some(format!("{day} {:02}:{:02}", at.hour, at.minute))
}

/// What the sidebar shows for one agent's login.
pub enum Shown {
    Loading,
    Message { text: &'static str, detail: Option<String> },
    /// `stale`: why this is an earlier reading.
    Limits { windows: Vec<Window>, stale: Option<String> },
}

pub struct Group {
    /// "Claude", or "Claude Pro" once the plan is known.
    pub name: String,
    pub shown: Shown,
}

fn shown(account: Option<&Account>, failed: Option<&str>) -> Shown {
    let Some(a) = account else {
        return failed.map_or(Shown::Loading, |e| Shown::Message { text: "Usage unavailable", detail: Some(e.to_owned()) });
    };
    let problem = a.problem.clone().filter(|p| !p.is_empty());
    let mut windows = a.limits.as_ref().map(|l| l.windows.clone()).unwrap_or_default();
    if !windows.is_empty() {
        // The session, the week, then any model's own weeks in the daemon's order.
        windows.sort_by_key(|w| ["five_hour", "seven_day"].iter().position(|id| *id == w.id).unwrap_or(2));
        return Shown::Limits { windows, stale: problem };
    }
    let text = match a.problem_kind.as_deref() {
        Some("cli_missing") => "Claude Code is not installed",
        // Before the login: a first reading that failed cannot tell whether there is one.
        Some("unavailable") => "Limits unavailable",
        _ if !a.signed_in => "Sign in to Claude Code to see limits",
        _ if problem.is_some() => "Limits unavailable",
        _ => return Shown::Message { text: "No usage limits on this plan", detail: None },
    };
    Shown::Message { text, detail: problem }
}

/// The agents signed in, and those whose login could not be read. With none, Claude alone, which then says what is missing.
pub fn groups(accounts: Option<&[Account]>, failed: Option<&str>) -> Vec<Group> {
    let all = accounts.unwrap_or_default();
    let mut known: Vec<Option<&Account>> =
        all.iter().filter(|a| a.signed_in || matches!(a.problem_kind.as_deref(), Some("unavailable" | "cli_missing"))).map(Some).collect();
    if known.is_empty() {
        known.push(all.iter().find(|a| a.provider == "claude"));
    }
    let named = |account: Option<&Account>| {
        let shown = shown(account, failed);
        let provider = match account.map(|a| a.provider.as_str()) {
            Some("codex") => "Codex",
            Some("agy") => "Antigravity",
            _ => "Claude",
        };
        let plan = account.and_then(|a| a.plan.as_deref()).map(str::trim).filter(|p| !p.is_empty() && matches!(shown, Shown::Limits { .. }));
        let name = plan.map_or_else(|| provider.to_owned(), |p| format!("{provider} {}{}", p[..1].to_uppercase(), &p[1..]));
        Group { name, shown }
    };
    known.into_iter().map(named).collect()
}

/// The window closest to its limit, with its agent's name: it stands for all of them while the meters are folded.
pub fn fullest(groups: &[Group]) -> Option<(&str, &Window)> {
    let mut most: Option<(&str, &Window)> = None;
    for g in groups {
        let Shown::Limits { windows, .. } = &g.shown else { continue };
        for w in windows {
            if most.is_none_or(|(_, m)| w.used_percent > m.used_percent) {
                most = Some((&g.name, w));
            }
        }
    }
    most
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: &str, used: f64) -> Window {
        Window { id: id.into(), label: id.into(), used_percent: used, resets_at: None }
    }

    fn account(provider: &str, plan: &str, windows: Vec<Window>) -> Account {
        Account { provider: provider.into(), device: true, signed_in: true, plan: Some(plan.into()), limits: Some(Limits { windows }), ..Default::default() }
    }

    fn text(a: Option<&Account>, failed: Option<&str>) -> &'static str {
        match shown(a, failed) {
            Shown::Message { text, .. } => text,
            _ => "",
        }
    }

    #[test]
    fn percent_and_severity() {
        assert_eq!([16.9, 0.2, 0.0, 140.0, -3.0].map(percent), [17, 1, 0, 100, 0]);
        assert_eq!([74.9, 75.0, 99.0, 100.0].map(severity), [Severity::Normal, Severity::Warn, Severity::Warn, Severity::Critical]);
    }

    #[test]
    fn counts_down_in_days_hours_or_minutes() {
        let now = time_ms("2026-12-08T13:24:00Z").unwrap();
        let left = |at| countdown(Some(at), now);
        assert_eq!(left("2026-12-08T18:10:00Z").as_deref(), Some("4h 46m"));
        assert_eq!(left("2026-12-09T23:00:00Z").as_deref(), Some("1d 9h"));
        assert_eq!(left("2026-12-08T13:36:00Z").as_deref(), Some("12m"));
        assert_eq!(left("2026-12-08T13:00:00Z"), None);
        assert_eq!(countdown(None, now), None);
    }

    #[test]
    fn a_reset_on_another_day_names_the_day() {
        let noon = time_ms("2026-12-08T12:00:00Z").unwrap();
        assert!(reset_time("2026-12-08T12:00:00Z", noon).unwrap().starts_with("today "));
        // Three days after a Tuesday, whatever the time zone.
        assert!(reset_time("2026-12-11T12:00:00Z", noon).unwrap().starts_with("Fri "));
    }

    #[test]
    fn explains_what_is_missing() {
        let with = |signed_in, kind: Option<&str>, problem: Option<&str>| Account {
            signed_in,
            problem_kind: kind.map(Into::into),
            problem: problem.map(Into::into),
            ..Default::default()
        };
        assert!(matches!(shown(None, None), Shown::Loading));
        assert_eq!(text(None, Some("boom")), "Usage unavailable");
        assert_eq!(text(Some(&with(false, Some("cli_missing"), None)), None), "Claude Code is not installed");
        assert_eq!(text(Some(&with(false, Some("other_login"), None)), None), "Sign in to Claude Code to see limits");
        assert_eq!(text(Some(&with(false, Some("unavailable"), Some("slow"))), None), "Limits unavailable");
        assert_eq!(text(Some(&with(true, None, None)), None), "No usage limits on this plan");
    }

    #[test]
    fn names_the_agents_and_finds_the_fullest_window() {
        let claude = account("claude", "pro", vec![window("seven_day_opus", 3.0), window("seven_day", 62.0), window("five_hour", 17.0)]);
        let codex = account("codex", "plus", vec![window("primary", 71.0)]);
        let all = groups(Some(&[claude.clone(), codex.clone()]), None);
        assert_eq!(all.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["Claude Pro", "Codex Plus"]);
        let Shown::Limits { windows, .. } = &all[0].shown else { panic!("limits") };
        assert_eq!(windows.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), ["five_hour", "seven_day", "seven_day_opus"]);
        assert_eq!(fullest(&all).map(|(name, w)| (name, w.id.as_str())), Some(("Codex Plus", "primary")));
        let signed_out = Account { signed_in: false, ..codex };
        assert_eq!(groups(Some(&[claude, signed_out]), None).len(), 1);
        assert_eq!(groups(None, None)[0].name, "Claude");
    }
}
