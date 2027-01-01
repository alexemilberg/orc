//! A daemon on another machine (`main/remote.ts`): `orcd serve` reached with a device token.
//!
//! While connected `/healthz` is polled; a server that stops answering or restarts is connected to again by
//! itself. A refused token is not retried: only a new one can fix it.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use serde_json::Value;

use super::{Interrupt, Reporter, Signal, events, healthy, reconnect_delay, wait, wait_for_signal};
use crate::api::{Api, Endpoint};
use crate::wire::{DaemonDetails, DaemonReady, DaemonState, FailReason};

const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
const HEALTH_EVERY: Duration = Duration::from_secs(10);
/// The longest wait between attempts.
const MAX_RETRY: Duration = Duration::from_secs(15);

/// Why a server cannot be used.
#[derive(Debug, PartialEq)]
pub struct Refused {
    pub message: String,
    pub detail: Option<String>,
    pub unauthorized: bool,
}

fn refused(message: impl Into<String>, detail: Option<String>) -> Refused {
    Refused { message: message.into(), detail, unauthorized: false }
}

/// The address a user typed: `http(s)://host[:port][/prefix]`, a bare host taken as `http://`. A path is kept,
/// for a reverse proxy that serves orcd under one.
pub fn normalize_url(raw: &str) -> Result<String, &'static str> {
    const INVALID: &str = "That is not a valid address.";
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("Enter the server's address.");
    }
    let (scheme, rest) = match raw.split_once("://") {
        Some((s, rest)) if s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c)) => {
            (s.to_ascii_lowercase(), rest)
        }
        _ => ("http".into(), raw),
    };
    if scheme != "http" && scheme != "https" {
        return Err("The address must start with http:// or https://.");
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    if authority.contains('@') {
        return Err("Leave credentials out of the address; the token goes in its own field.");
    }
    if tail.contains(['?', '#']) {
        return Err("The address cannot have a query or fragment.");
    }
    // The colons in `[::1]` are not a port's.
    let (host, port) = match authority.rfind(':') {
        Some(i) if !authority[i..].contains(']') => (&authority[..i], &authority[i + 1..]),
        _ => (authority, ""),
    };
    if host.is_empty() {
        return Err(if authority.is_empty() { "The address needs a host." } else { INVALID });
    }
    let plain = |s: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c));
    let ip6 = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).is_some_and(|h| h.parse::<std::net::Ipv6Addr>().is_ok());
    if !(plain(host) || ip6) || tail.contains(|c: char| c.is_whitespace() || c.is_control()) {
        return Err(INVALID);
    }
    let port = if port.is_empty() { None } else { Some(port.parse::<u16>().map_err(|_| INVALID)?) };
    let port = port.filter(|p| *p != default_port(&scheme)).map_or(String::new(), |p| format!(":{p}"));
    Ok(format!("{scheme}://{}{port}{}", host.to_ascii_lowercase(), tail.trim_end_matches('/')))
}

fn default_port(scheme: &str) -> u16 {
    if scheme == "https" { 443 } else { 80 }
}

/// `host:port[/prefix]` of a normalized address, for showing where the app is connected.
pub fn url_address(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("http", url));
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let has_port = host.rfind(':').is_some_and(|i| !host[i..].contains(']'));
    if has_port { rest.to_owned() } else { format!("{host}:{}{path}", default_port(scheme)) }
}

/// Whether this app and a daemon of `daemon`'s version are meant to work together: the same major and minor
/// version, as the API may change in a minor release. Unreadable versions pass.
pub fn versions_match(app: &str, daemon: &str) -> bool {
    fn read(v: &str) -> Option<(u64, u64)> {
        let v = v.trim();
        let mut parts = v.strip_prefix('v').unwrap_or(v).split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?;
        let digits = minor.find(|c: char| !c.is_ascii_digit()).unwrap_or(minor.len());
        Some((major, minor[..digits].parse().ok()?))
    }
    match (read(app), read(daemon)) {
        (Some(a), Some(d)) => a == d,
        _ => true,
    }
}

/// Checks that `url` is an orc daemon and that it takes `token`.
pub fn probe(api: &Api, url: &str, token: &str) -> Result<DaemonDetails, Refused> {
    let silent = |detail: String| refused(format!("The server at {url} does not answer."), Some(detail));
    let get = |path: &str, bearer: Option<&str>| {
        let mut req = api.http().get(format!("{url}{path}"));
        if let Some(t) = bearer {
            req = req.header("Authorization", format!("Bearer {t}"));
        }
        let mut res = req.config().timeout_global(Some(PROBE_TIMEOUT)).build().call().map_err(|e| silent(e.to_string()))?;
        let body: Value = serde_json::from_reader(res.body_mut().as_reader()).unwrap_or(Value::Null);
        Ok::<_, Refused>((res.status().as_u16(), body))
    };
    let (status, health) = get("/healthz", None)?;
    if !(200..300).contains(&status) || health["service"] != "orcd" {
        return Err(refused(format!("{url} answers, but it is not an orc daemon."), Some(format!("GET /healthz answered {status}."))));
    }
    let (status, body) = get("/api/v1/daemon", Some(token))?;
    if status == 401 {
        return Err(Refused {
            message: "The server refused this computer's token.".into(),
            detail: Some("Make a new one on the server with `orcd token create <name>`.".into()),
            unauthorized: true,
        });
    }
    if !(200..300).contains(&status) || !body["version"].is_string() {
        return Err(refused(format!("The server answered {status}."), body["message"].as_str().map(str::to_owned)));
    }
    serde_json::from_value(body).map_err(|e| refused(format!("The server answered {status}."), Some(e.to_string())))
}

/// Keeps the app connected until told to stop.
pub fn run(to: &Reporter, url: &str, token: &str, signals: &Receiver<Signal>) {
    let cursor = events::Cursor::default();
    loop {
        to.report(DaemonState::Starting, None);
        let Interrupt(signal) = keep_connected(to, url, token, &cursor, signals);
        if matches!(signal, Signal::Stop) {
            return;
        }
    }
}

fn keep_connected(to: &Reporter, url: &str, token: &str, cursor: &events::Cursor, signals: &Receiver<Signal>) -> Interrupt {
    let mut attempt = 0;
    loop {
        let info = match probe(&to.api, url, token) {
            Ok(info) => info,
            Err(e) => {
                let reason = Some(if e.unauthorized { FailReason::Unauthorized } else { FailReason::Unreachable });
                to.report(DaemonState::Failed { message: e.message, detail: e.detail, reason }, None);
                if e.unauthorized {
                    return wait_for_signal(signals);
                }
                if let Err(i) = wait(signals, (reconnect_delay(attempt) * 2).min(MAX_RETRY)) {
                    return i;
                }
                attempt += 1;
                continue;
            }
        };
        attempt = 0;
        let end = Endpoint { base: url.into(), token: token.into() };
        let _stream = events::follow(to, end.clone(), cursor.clone());
        let app = crate::platform::app_version();
        let ready = DaemonReady {
            pid: info.pid,
            version_mismatch: (!versions_match(app, &info.version)).then(|| (app.to_owned(), info.version.clone())),
            version: info.version,
            home: info.home,
            address: url_address(url),
        };
        let pid = ready.pid;
        to.report(DaemonState::Ready(ready), Some(end));
        loop {
            if let Err(i) = wait(signals, HEALTH_EVERY) {
                return i;
            }
            match healthy(&to.api, url) {
                Some(now) if now == pid => {}
                // Another daemon there now: connect again from the start.
                Some(_) => break,
                None => {
                    let message = format!("Lost the connection to {url}. Reconnecting…");
                    to.report(DaemonState::Failed { message, detail: None, reason: Some(FailReason::Unreachable) }, None);
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn reads_addresses_as_typed() {
        for (typed, url) in [
            ("box", "http://box"),
            (" box:3301/ ", "http://box:3301"),
            ("HTTPS://Box.Example:443/orc//", "https://box.example/orc"),
            ("http://[::1]:3301", "http://[::1]:3301"),
            ("http://[::1]", "http://[::1]"),
        ] {
            assert_eq!(normalize_url(typed).as_deref(), Ok(url), "{typed}");
        }
        for (typed, why) in [
            ("  ", "Enter the server's address."),
            ("ftp://box", "The address must start with http:// or https://."),
            ("http://me:pw@box", "Leave credentials out of the address; the token goes in its own field."),
            ("box/?a=1", "The address cannot have a query or fragment."),
            ("http://", "The address needs a host."),
            ("http://a b", "That is not a valid address."),
            ("box:99999", "That is not a valid address."),
        ] {
            assert_eq!(normalize_url(typed), Err(why), "{typed}");
        }
    }

    #[test]
    fn shows_the_port() {
        assert_eq!(url_address("http://box"), "box:80");
        assert_eq!(url_address("https://box/orc"), "box:443/orc");
        assert_eq!(url_address("http://box:3301"), "box:3301");
        assert_eq!(url_address("http://[::1]"), "[::1]:80");
    }

    #[test]
    fn versions_match_on_major_and_minor() {
        assert!(versions_match("0.49.2", "0.49.7") && versions_match("v1.2.0", "1.2.0-beta.1"));
        assert!(!versions_match("0.49.2", "0.50.0") && !versions_match("0.4.0", "0.49.0"));
        assert!(versions_match("dev", "0.49.2") && versions_match("0.49.2", "unknown"));
    }

    /// Answers each connection with the next of `replies`.
    fn server(replies: Vec<(u16, &'static str)>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for (status, body) in replies {
                let (mut s, _) = listener.accept().unwrap();
                let mut seen = vec![];
                while !seen.ends_with(b"\r\n\r\n") {
                    let mut b = [0];
                    s.read_exact(&mut b).unwrap();
                    seen.push(b[0]);
                }
                write!(s, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        url
    }

    #[test]
    fn a_probe_says_what_is_wrong() {
        let api = Api::new();
        let orc = (200, r#"{"status":"ok","service":"orcd","pid":5}"#);
        let ok = server(vec![orc, (200, r#"{"version":"0.49.2","pid":5,"home":"/h"}"#)]);
        assert_eq!(probe(&api, &ok, "secret").unwrap().pid, 5);
        let other = server(vec![(404, "nope")]);
        let e = probe(&api, &other, "secret").unwrap_err();
        assert_eq!((e.message, e.detail.as_deref()), (format!("{other} answers, but it is not an orc daemon."), Some("GET /healthz answered 404.")));
        let e = probe(&api, &server(vec![orc, (401, "{}")]), "secret").unwrap_err();
        assert!(e.unauthorized && e.message == "The server refused this computer's token.");
        let e = probe(&api, &server(vec![orc, (500, r#"{"message":"broken"}"#)]), "secret").unwrap_err();
        assert_eq!((e.message.as_str(), e.detail.as_deref()), ("The server answered 500.", Some("broken")));
        let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let e = probe(&api, &format!("http://{gone}"), "secret").unwrap_err();
        assert!(e.message == format!("The server at http://{gone} does not answer.") && !e.detail.unwrap().contains("secret"));
    }
}
