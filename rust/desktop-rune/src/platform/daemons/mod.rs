//! The daemons the app is connected to (`main/daemon-hub.ts`): this computer's own and any number of
//! servers, each followed by a thread of its own that reports here.

mod events;
mod local;
pub mod remote;

pub use local::daemon_binary;

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use rune::{AppHandle, Tx};
use serde_json::Value;

use crate::api::{Api, Endpoint};
use crate::app::App;
use crate::wire::{DaemonInfo, DaemonState, FailReason};

/// How a daemon is reached. No `Debug`: it holds a token.
#[derive(Clone, PartialEq)]
pub enum Link {
    /// This computer's own.
    Local,
    Server { url: String, token: String },
    /// Cannot be connected to as saved (an unreadable token, a bad `ORC_REMOTE_URL`).
    Broken { message: String, reason: Option<FailReason> },
}

/// One daemon the app should be connected to.
#[derive(Clone, PartialEq)]
pub struct Spec {
    pub id: String,
    pub label: String,
    pub link: Link,
}

/// What the app tells a daemon's thread.
pub enum Signal {
    Stop,
    Restart,
}

/// The end of a wait in a daemon's thread that something else than time ended.
pub struct Interrupt(pub Signal);

/// Waits, unless the app wants something else first.
fn wait(signals: &Receiver<Signal>, time: Duration) -> Result<(), Interrupt> {
    match signals.recv_timeout(time) {
        Ok(s) => Err(Interrupt(s)),
        Err(RecvTimeoutError::Timeout) => Ok(()),
        Err(RecvTimeoutError::Disconnected) => Err(Interrupt(Signal::Stop)),
    }
}

fn wait_for_signal(signals: &Receiver<Signal>) -> Interrupt {
    Interrupt(signals.recv().unwrap_or(Signal::Stop))
}

/// A running daemon thread.
pub struct Worker {
    signals: Sender<Signal>,
    thread: JoinHandle<()>,
}

struct Entry {
    spec: Spec,
    /// Tells this connection's reports from those of one it replaced.
    serial: u64,
    state: DaemonState,
    worker: Option<Worker>,
}

#[derive(Default)]
pub struct Hub {
    entries: Vec<Entry>,
    serial: u64,
}

/// What a daemon's thread works with.
#[derive(Clone)]
pub struct Reporter {
    pub id: String,
    serial: u64,
    pub api: Api,
    handle: AppHandle<App>,
}

impl Reporter {
    fn report(&self, state: DaemonState, endpoint: Option<Endpoint>) {
        let (id, serial) = (self.id.clone(), self.serial);
        self.handle.update(move |app, tx| {
            if app.platform.hub.report(&id, serial, state) {
                app.api.set_endpoint(&id, endpoint);
                publish(app, tx);
            }
        });
    }
}

impl Hub {
    pub fn list(&self) -> Vec<DaemonInfo> {
        self.entries.iter().map(|e| DaemonInfo { id: e.spec.id.clone(), label: e.spec.label.clone(), state: e.state.clone() }).collect()
    }

    /// Makes the daemons match `specs`: unchanged connections keep running with their chats, changed ones are
    /// replaced. Returns the ids whose endpoint is no longer good.
    fn sync(&mut self, specs: Vec<Spec>, mut start: impl FnMut(&Spec, u64, Option<Worker>) -> Option<Worker>) -> Vec<String> {
        let mut old = std::mem::take(&mut self.entries);
        for spec in specs {
            let at = old.iter().position(|e| e.spec.id == spec.id);
            let mut before = at.map(|i| old.remove(i));
            if let Some(kept) = before.take_if(|e| e.spec.link == spec.link) {
                self.entries.push(Entry { spec, ..kept });
                continue;
            }
            self.serial += 1;
            let state = match &spec.link {
                Link::Broken { message, reason } => DaemonState::Failed { message: message.clone(), detail: None, reason: *reason },
                _ => DaemonState::Starting,
            };
            let stopping = before.and_then(|e| e.worker).inspect(Worker::stop);
            let worker = start(&spec, self.serial, stopping);
            self.entries.push(Entry { spec, serial: self.serial, state, worker });
        }
        for e in &old {
            if let Some(w) = &e.worker {
                w.stop();
            }
        }
        old.into_iter().map(|e| e.spec.id).chain(self.entries.iter().filter(|e| !e.state.is_ready()).map(|e| e.spec.id.clone())).collect()
    }

    /// Takes a report; false when it comes from a connection since dropped or replaced.
    fn report(&mut self, id: &str, serial: u64, state: DaemonState) -> bool {
        let Some(e) = self.entries.iter_mut().find(|e| e.spec.id == id && e.serial == serial) else { return false };
        e.state = state;
        true
    }

    fn is_current(&self, id: &str, serial: u64) -> bool {
        self.entries.iter().any(|e| e.spec.id == id && e.serial == serial)
    }

    /// Shows it starting at once; its thread reports from there.
    fn restart(&mut self, id: &str) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.spec.id == id)
            && let Some(w) = &e.worker
        {
            w.signals.send(Signal::Restart).ok();
            e.state = DaemonState::Starting;
        }
    }

    /// Stops every daemon thread and hands them over to wait for. A daemon we started has stopped once its thread ends.
    pub fn stop_all(&mut self) -> Vec<Worker> {
        self.entries.drain(..).filter_map(|e| e.worker).inspect(Worker::stop).collect()
    }
}

impl Worker {
    fn stop(&self) {
        self.signals.send(Signal::Stop).ok();
    }

    /// Blocks until its thread has ended.
    pub fn join(self) {
        self.thread.join().ok();
    }
}

fn publish(app: &mut App, tx: &mut Tx) {
    let list = app.platform.hub.list();
    app.set_daemons(list, tx);
}

pub fn restart(app: &mut App, id: &str, tx: &mut Tx) {
    app.platform.hub.restart(id);
    publish(app, tx);
}

/// Connects to exactly these daemons.
pub fn connect(app: &mut App, specs: Vec<Spec>, tx: &mut Tx) {
    let (api, handle) = (app.api.clone(), app.handle.clone());
    // Another address under the same id is another daemon.
    let address = |e: &Entry| match &e.spec.link {
        Link::Server { url, .. } => Some((e.spec.id.clone(), url.clone())),
        _ => None,
    };
    let before: Vec<_> = app.platform.hub.entries.iter().filter_map(address).collect();
    let gone = app.platform.hub.sync(specs, |spec, serial, before| {
        let (signals, inbox) = mpsc::channel();
        let link = Reporter { id: spec.id.clone(), serial, api: api.clone(), handle: handle.clone() };
        let run: Box<dyn FnOnce() + Send> = match spec.link.clone() {
            Link::Broken { .. } => return None,
            Link::Local => Box::new(move || local::run(&link, &inbox)),
            Link::Server { url, token } => Box::new(move || remote::run(&link, &url, &token, &inbox)),
        };
        // Two of this computer's daemons must never share the home folder: the old one ends first.
        let thread = std::thread::spawn(move || {
            if let Some(before) = before {
                before.join();
            }
            run();
        });
        Some(Worker { signals, thread })
    });
    let after: Vec<_> = app.platform.hub.entries.iter().filter_map(address).collect();
    for id in gone {
        app.api.set_endpoint(&id, None);
        let known = app.platform.hub.entries.iter().any(|e| e.spec.id == id);
        let moved = before.iter().any(|(b, url)| *b == id && !after.contains(&(id.clone(), url.clone())));
        if app.data.daemon(&id).is_some() && (!known || moved) {
            super::notifier::remove_daemon(app, &id);
        }
    }
    publish(app, tx);
}

/// Doubles from half a second to five.
fn reconnect_delay(attempt: u32) -> Duration {
    Duration::from_millis((500u64 << attempt.min(10)).min(5000))
}

/// `GET <base>/healthz`: the daemon's process, when it is orc's.
fn healthy(api: &Api, base: &str) -> Option<u32> {
    let mut res = api.http().get(format!("{base}/healthz")).config().timeout_global(Some(Duration::from_secs(8))).build().call().ok()?;
    let body: Value = serde_json::from_reader(res.body_mut().as_reader()).ok()?;
    (res.status().is_success() && body["service"] == "orcd").then(|| body["pid"].as_u64().unwrap_or(0) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::DaemonReady;

    fn spec(id: &str, label: &str, token: &str) -> Spec {
        let link = if id == "local" { Link::Local } else { Link::Server { url: format!("http://{id}"), token: token.into() } };
        Spec { id: id.into(), label: label.into(), link }
    }

    fn sync(hub: &mut Hub, specs: Vec<Spec>) -> (Vec<String>, Vec<String>) {
        let mut started = vec![];
        let gone = hub.sync(specs, |s, _, _| {
            started.push(s.id.clone());
            None
        });
        (started, gone)
    }

    #[test]
    fn unchanged_daemons_keep_running_and_changed_ones_are_replaced() {
        let mut hub = Hub::default();
        assert_eq!(sync(&mut hub, vec![spec("local", "This computer", ""), spec("a", "a:80", "t")]).0, ["local", "a"]);
        let first = hub.entries[1].serial;
        let ready = DaemonState::Ready(DaemonReady::default());
        assert!(hub.report("a", first, ready.clone()));
        // A new name alone does not reconnect.
        let (started, gone) = sync(&mut hub, vec![spec("local", "This computer", ""), spec("a", "Work", "t")]);
        assert!(started.is_empty() && !gone.contains(&"a".into()));
        assert_eq!((hub.list()[1].label.as_str(), &hub.list()[1].state), ("Work", &ready));
        // A new token does, and the old connection's reports are dropped.
        assert_eq!(sync(&mut hub, vec![spec("local", "This computer", ""), spec("a", "Work", "t2")]).0, ["a"]);
        assert!(!hub.report("a", first, ready.clone()));
        assert_eq!(hub.list()[1].state, DaemonState::Starting);
        assert_eq!(sync(&mut hub, vec![spec("a", "Work", "t2")]).1[0], "local");
        assert!(!hub.report("local", 1, ready));
    }

    #[test]
    fn a_broken_connection_is_shown_failed_and_never_started() {
        let mut hub = Hub::default();
        let link = Link::Broken { message: "No token".into(), reason: Some(FailReason::Unauthorized) };
        hub.sync(vec![Spec { id: "a".into(), label: "a".into(), link }], |_, _, _| None);
        assert!(matches!(&hub.list()[0].state, DaemonState::Failed { message, .. } if message == "No token"));
    }

    #[test]
    fn waits_longer_after_each_failure() {
        let ms: Vec<u128> = (0..5).map(|n| reconnect_delay(n).as_millis()).collect();
        assert_eq!(ms, [500, 1000, 2000, 4000, 5000]);
    }
}
