//! Follows a daemon's change stream (`main/event-stream.ts`).
//!
//! The first connection starts at the head, as the app loads the current state itself. Every frame's id is
//! remembered, so a reconnect replays exactly what was missed.

use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use super::{Reporter, reconnect_delay};
use crate::api::Endpoint;
use crate::wire::{ChangeEvent, qualify};

/// The last change seen of one daemon, kept while it restarts or reconnects.
pub type Cursor = Arc<Mutex<Option<u64>>>;

/// Follows until dropped.
pub struct Stream(Arc<AtomicBool>);

impl Drop for Stream {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// One server-sent event.
#[derive(Debug, Default, PartialEq)]
struct Frame {
    id: Option<u64>,
    event: String,
    data: String,
}

/// Reads frames until `each` says stop or the stream ends.
fn read_frames(stream: impl BufRead, mut each: impl FnMut(Frame) -> bool) {
    let mut frame = Frame::default();
    for line in stream.lines() {
        let Ok(line) = line else { return };
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            if frame != Frame::default() && !each(std::mem::take(&mut frame)) {
                return;
            }
            continue;
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "id" => frame.id = value.parse().ok(),
            "event" => frame.event = value.into(),
            "data" => {
                if !frame.data.is_empty() {
                    frame.data.push('\n');
                }
                frame.data.push_str(value);
            }
            _ => {}
        }
    }
}

/// The change in a frame, its ids qualified; None for cursors, heartbeats and what cannot be read.
fn change(frame: &Frame, daemon: &str) -> Option<ChangeEvent> {
    if matches!(frame.event.as_str(), "cursor" | "heartbeat") {
        return None;
    }
    let mut event: ChangeEvent = serde_json::from_str(&frame.data).ok()?;
    if event.kind.is_empty() {
        return None;
    }
    event.daemon_id = daemon.into();
    if !event.project_id.is_empty() {
        event.project_id = qualify(daemon, &event.project_id);
    }
    event.session_id = event.session_id.map(|id| qualify(daemon, &id));
    Some(event)
}

/// Starts following, and returns once connected (or shortly after, when it is not), so a list loaded from here
/// on misses no change.
pub fn follow(to: &Reporter, end: Endpoint, cursor: Cursor) -> Stream {
    let stopped = Arc::new(AtomicBool::new(false));
    let (stop, to) = (stopped.clone(), to.clone());
    let (opened, open) = mpsc::channel();
    std::thread::spawn(move || {
        let mut attempt = 0;
        while !stop.load(Ordering::Relaxed) {
            let after = cursor.lock().unwrap().map_or("latest".into(), |n| n.to_string());
            let res = to
                .api
                .http()
                .get(format!("{}/api/v1/events?after={after}", end.base))
                .header("Authorization", format!("Bearer {}", end.token))
                .header("Accept", "text/event-stream")
                .call();
            if let Ok(res) = res
                && res.status().is_success()
            {
                attempt = 0;
                opened.send(()).ok();
                read_frames(BufReader::new(res.into_body().into_reader()), |frame| {
                    if stop.load(Ordering::Relaxed) {
                        return false;
                    }
                    if let Some(id) = frame.id {
                        *cursor.lock().unwrap() = Some(id);
                    }
                    if let Some(event) = change(&frame, &to.id) {
                        let (id, serial) = (to.id.clone(), to.serial);
                        // Whatever it changes loads in the background and draws then.
                        to.handle.update_if(move |app, tx| {
                            if app.platform.hub.is_current(&id, serial) {
                                app.change(&event, tx);
                            }
                            false
                        });
                    }
                    true
                });
            }
            if !stop.load(Ordering::Relaxed) {
                std::thread::sleep(reconnect_delay(attempt));
                attempt += 1;
            }
        }
    });
    open.recv_timeout(Duration::from_secs(2)).ok();
    Stream(stopped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_frames_and_qualifies_their_ids() {
        let raw = "id: 7\nevent: cursor\ndata: {}\n\n: note\n\nid: 8\r\ndata: {\"type\":\"session_updated\",\r\ndata: \"projectId\":\"orc\",\"sessionId\":\"orc-1\"}\r\n\r\nevent: heartbeat\ndata: {}\n\ndata: nope\n\nid: 9\ndata: lost";
        let mut frames = vec![];
        read_frames(raw.as_bytes(), |f| {
            frames.push(f);
            true
        });
        assert_eq!(frames.iter().map(|f| f.id).collect::<Vec<_>>(), [Some(7), Some(8), None, None], "an unfinished frame is dropped");
        let read: Vec<ChangeEvent> = frames.iter().filter_map(|f| change(f, "a")).collect();
        assert_eq!(read.len(), 1);
        assert_eq!((read[0].daemon_id.as_str(), read[0].project_id.as_str(), read[0].session_id.as_deref()), ("a", "a:orc", Some("a:orc-1")));
    }
}
