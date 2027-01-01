//! Which daemons the app connects to: its own, any number of servers, or both (`main/connection-settings.ts`).
//! Kept in `<orc home>/rune/connections.json`; each server's token is in the system's credential store, never here.
//!
//! `ORC_REMOTE_URL` (with `ORC_REMOTE_TOKEN`) connects to that one server for a run instead, without touching the file.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use rune::Tx;
use rune::credentials::{CredentialError, Credentials};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::daemons::remote::{normalize_url, probe, url_address};
use super::daemons::{self, Link, Spec};
use super::{ConnectionChange, Connections, Server, random_hex};
use crate::api::Api;
use crate::app::App;
use crate::prefs::{app_dir, write_atomic};
use crate::wire::{ENV_DAEMON, FailReason, LOCAL_DAEMON};

/// What the app calls its own daemon; no server can take this name.
const LOCAL_LABEL: &str = "This computer";
const MAX_NAME: usize = 64;
const CREDENTIAL_SERVICE: &str = "dev.orc.desktop.rune";
const NOT_SAVED: &str = "That server is not saved any more.";
const NO_TOKEN: &str = "Enter this computer's token for the server.";
const UNREADABLE: &str = "The saved token for this server could not be read on this computer. Enter it again in Settings.";

type Failure = (String, Option<String>);

fn plain(message: impl Into<String>) -> Failure {
    (message.into(), None)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct SavedServer {
    id: String,
    url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct File {
    local: bool,
    servers: Vec<SavedServer>,
}

/// What a user filled in for a server.
struct Input<'a> {
    id: Option<&'a str>,
    url: &'a str,
    name: Option<&'a str>,
}

/// A name as saved: on one line and capped by character.
fn clean_name(name: &str) -> Option<String> {
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NAME).collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

impl File {
    /// Lenient: anything malformed means this computer only.
    fn parse(raw: Option<&[u8]>) -> Self {
        let value: Value = raw.and_then(|r| serde_json::from_slice(r).ok()).unwrap_or(Value::Null);
        let mut servers: Vec<SavedServer> = vec![];
        for s in value["servers"].as_array().into_iter().flatten() {
            let (Some(id), Some(url)) = (s["id"].as_str(), s["url"].as_str()) else { continue };
            if id.is_empty() || id == LOCAL_DAEMON || id == ENV_DAEMON || servers.iter().any(|o| o.id == id) {
                continue;
            }
            servers.push(SavedServer { id: id.into(), url: url.into(), name: s["name"].as_str().and_then(clean_name), enabled: s["enabled"] == true });
        }
        Self { local: value["local"].as_bool().unwrap_or(true), servers }
    }

    /// Why server `id`, or a new one, cannot have this name.
    fn name_error(&self, name: &str, id: Option<&str>) -> Option<String> {
        let clean = clean_name(name)?.to_lowercase();
        if clean == LOCAL_LABEL.to_lowercase() {
            return Some(format!("\"{LOCAL_LABEL}\" is this computer's name; choose another."));
        }
        let taken = self.servers.iter().filter(|s| Some(s.id.as_str()) != id).filter_map(|s| s.name.as_ref()).find(|n| n.to_lowercase() == clean)?;
        Some(format!("Another server is already called \"{taken}\"."))
    }

    /// The server a save is about: the one with the id, else the one with this address.
    fn find(&self, input: &Input) -> Option<&SavedServer> {
        self.servers.iter().find(|s| input.id.map_or(s.url == input.url, |id| s.id == id))
    }

    /// Whether only a saved server's name changes. That is saved without connecting, so it works while the
    /// server is down, and leaves it on or off.
    fn is_rename(&self, input: &Input) -> bool {
        let Some(name) = input.name else { return false };
        input.id.is_some() && self.find(input).is_some_and(|s| s.url == input.url && s.name != clean_name(name))
    }

    fn check(&self, input: &Input) -> Result<(), Failure> {
        let existing = self.find(input).map(|s| s.id.as_str());
        if input.id.is_some() && existing.is_none() {
            return Err(plain(NOT_SAVED));
        }
        if self.servers.iter().any(|s| s.url == input.url && Some(s.id.as_str()) != existing) {
            return Err(plain("A server with this address is already saved."));
        }
        input.name.and_then(|n| self.name_error(n, existing)).map_or(Ok(()), |e| Err(plain(e)))
    }

    /// Saves a checked server, switched on, under `id`. No name keeps the saved one, an empty one clears it.
    fn save(&mut self, input: &Input, id: &str) {
        match self.servers.iter_mut().find(|s| s.id == id) {
            Some(s) => {
                s.url = input.url.into();
                s.enabled = true;
                if let Some(name) = input.name {
                    s.name = clean_name(name);
                }
            }
            None => self.servers.push(SavedServer { id: id.into(), url: input.url.into(), name: input.name.and_then(clean_name), enabled: true }),
        }
    }

    fn server_mut(&mut self, id: &str) -> Result<&mut SavedServer, Failure> {
        self.servers.iter_mut().find(|s| s.id == id).ok_or_else(|| plain(NOT_SAVED))
    }
}

/// The server `ORC_REMOTE_URL` names.
fn env_spec(url: &str, token: &str) -> Spec {
    match normalize_url(url) {
        Ok(url) => Spec { id: ENV_DAEMON.into(), label: url_address(&url), link: Link::Server { url, token: token.trim().into() } },
        Err(reason) => {
            let link = Link::Broken { message: format!("ORC_REMOTE_URL: {reason}"), reason: Some(FailReason::Unauthorized) };
            Spec { id: ENV_DAEMON.into(), label: "ORC_REMOTE_URL".into(), link }
        }
    }
}

/// The saved connections and their tokens, for worker threads: every call may block.
struct Store {
    path: PathBuf,
    credentials: Credentials,
    env: Option<(String, String)>,
}

impl Store {
    fn file(&self) -> File {
        File::parse(std::fs::read(&self.path).ok().as_deref())
    }

    fn token(&self, id: &str) -> Option<String> {
        let found = self.credentials.read_account(CREDENTIAL_SERVICE, id).ok()??;
        String::from_utf8(found.secret().to_vec()).ok()
    }

    fn write(&self, file: &File) -> Result<(), Failure> {
        let text = serde_json::to_vec_pretty(file).unwrap_or_default();
        write_atomic(&self.path, &text).map_err(|e| ("The servers could not be saved.".into(), Some(e.to_string())))
    }

    fn specs(&self, file: &File) -> Vec<Spec> {
        if let Some((url, token)) = &self.env {
            return vec![env_spec(url, token)];
        }
        let local = Spec { id: LOCAL_DAEMON.into(), label: LOCAL_LABEL.into(), link: Link::Local };
        let servers = file.servers.iter().filter(|s| s.enabled).map(|s| Spec {
            id: s.id.clone(),
            label: s.name.clone().unwrap_or_else(|| url_address(&s.url)),
            link: match self.token(&s.id) {
                Some(token) => Link::Server { url: s.url.clone(), token },
                None => Link::Broken { message: UNREADABLE.into(), reason: Some(FailReason::Unauthorized) },
            },
        });
        file.local.then_some(local).into_iter().chain(servers).collect()
    }

    fn view(&self, file: &File) -> Connections {
        Connections {
            local: file.local,
            // One is only ever saved with a token.
            servers: file.servers.iter().map(|s| Server { id: s.id.clone(), url: s.url.clone(), name: s.name.clone(), has_token: true, enabled: s.enabled }).collect(),
            from_env: self.env.as_ref().map(|(url, _)| normalize_url(url).unwrap_or_default()),
        }
    }

    /// Makes a change; returns the version of a server that was connected to. `probe` tries one first.
    fn change(&self, change: ConnectionChange, probe: impl FnOnce(&str, &str) -> Result<String, Failure>) -> Result<Option<String>, Failure> {
        if self.env.is_some() {
            return Err(plain("ORC_REMOTE_URL chose the server for this run; start orc without it to change servers here."));
        }
        let mut file = self.file();
        match change {
            ConnectionChange::Local(on) => file.local = on,
            ConnectionChange::ServerEnabled { id, enabled } => file.server_mut(&id)?.enabled = enabled,
            ConnectionChange::RemoveServer(id) => {
                file.servers.retain(|s| s.id != id);
                self.write(&file)?;
                self.credentials.delete_account(CREDENTIAL_SERVICE, &id).ok();
                return Ok(None);
            }
            ConnectionChange::SaveServer { id, url, token, name } => return self.save(file, id.as_deref(), &url, token.as_deref(), name.as_deref(), probe),
        }
        self.write(&file)?;
        Ok(None)
    }

    fn save(
        &self,
        mut file: File,
        id: Option<&str>,
        url: &str,
        token: Option<&str>,
        name: Option<&str>,
        probe: impl FnOnce(&str, &str) -> Result<String, Failure>,
    ) -> Result<Option<String>, Failure> {
        let url = normalize_url(url).map_err(plain)?;
        let input = Input { id, url: &url, name };
        let typed = token.map(str::trim).filter(|t| !t.is_empty());
        // What cannot be saved fails before the server is tried.
        file.check(&input)?;
        let existing = file.find(&input).map(|s| s.id.clone());
        let saved = existing.as_deref().and_then(|id| self.token(id));
        if typed.is_none() && saved.is_some() && file.is_rename(&input) {
            file.server_mut(id.unwrap_or_default())?.name = name.and_then(clean_name);
            self.write(&file)?;
            return Ok(None);
        }
        let token = typed.map(str::to_owned).or(saved).ok_or_else(|| plain(NO_TOKEN))?;
        let version = probe(&url, &token)?;
        let id = existing.unwrap_or_else(|| random_hex(16));
        if typed.is_some() {
            let refused = |e: CredentialError| ("The token could not be kept in this computer's credential store.".to_owned(), Some(e.to_string()));
            self.credentials.write_account(CREDENTIAL_SERVICE, &id, token.as_bytes()).map_err(refused)?;
        }
        file.save(&input, &id);
        self.write(&file)?;
        Ok(Some(version))
    }
}

#[derive(Default)]
pub struct State {
    view: Option<Connections>,
    /// Held while a change is made, so one builds on the last.
    changing: Arc<Mutex<()>>,
}

impl State {
    pub fn view(&self) -> Connections {
        self.view.clone().unwrap_or(Connections { local: true, ..Default::default() })
    }
}

fn store() -> Store {
    let var = |name| std::env::var(name).ok().map(|v: String| v.trim().to_owned()).filter(|v| !v.is_empty());
    let env = var("ORC_REMOTE_URL").map(|url| (url, var("ORC_REMOTE_TOKEN").unwrap_or_default()));
    Store { path: app_dir().join("connections.json"), credentials: Credentials::system(), env }
}

fn read(store: &Store) -> (Connections, Vec<Spec>) {
    let file = store.file();
    (store.view(&file), store.specs(&file))
}

/// Connects to the saved daemons.
pub fn start(app: &App) {
    app.spawn(|_| read(&store()), apply);
}

fn apply(app: &mut App, (view, specs): (Connections, Vec<Spec>), tx: &mut Tx) {
    app.platform.connections.view = Some(view);
    if !app.platform.quitting {
        daemons::connect(app, specs, tx);
    }
}

fn try_server(api: &Api, url: &str, token: &str) -> Result<String, Failure> {
    probe(api, url, token).map(|d| d.version).map_err(|e| (e.message, e.detail))
}

pub fn change(app: &App, change: ConnectionChange, done: impl FnOnce(&mut App, Result<Option<String>, Failure>, &mut Tx) + Send + 'static) {
    let changing = app.platform.connections.changing.clone();
    app.spawn(
        move |api| {
            let _one = changing.lock();
            let store = store();
            let result = store.change(change, |url, token| try_server(api, url, token));
            let now = result.is_ok().then(|| read(&store));
            (result, now)
        },
        |app, (result, now), tx| {
            if let Some(now) = now {
                apply(app, now, tx);
            }
            done(app, result, tx);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(Store);

    impl Drop for Temp {
        fn drop(&mut self) {
            std::fs::remove_file(&self.0.path).ok();
        }
    }

    fn temp() -> Temp {
        let path = std::env::temp_dir().join(format!("orc-connections-{}.json", random_hex(8)));
        Temp(Store { path, credentials: Credentials::memory(), env: None })
    }

    impl Temp {
        fn save(&self, id: Option<&str>, url: &str, token: Option<&str>, name: Option<&str>) -> Result<Option<String>, String> {
            let own = |s: Option<&str>| s.map(str::to_owned);
            let change = ConnectionChange::SaveServer { id: own(id), url: url.into(), token: own(token), name: own(name) };
            self.0.change(change, |_, _| Ok("1.0.0".into())).map_err(|e| e.0)
        }

        fn servers(&self) -> Vec<SavedServer> {
            self.0.file().servers
        }

        fn links(&self) -> Vec<String> {
            let show = |s: Spec| match s.link {
                Link::Local => format!("{}: local", s.label),
                Link::Server { url, token } => format!("{}: {url} {token}", s.label),
                Link::Broken { message, .. } => format!("{}: {message}", s.label),
            };
            self.0.specs(&self.0.file()).into_iter().map(show).collect()
        }
    }

    #[test]
    fn a_missing_or_broken_file_means_this_computer_only() {
        for raw in [None, Some("{nope"), Some("42"), Some("{}")] {
            assert_eq!(File::parse(raw.map(str::as_bytes)), File { local: true, servers: vec![] });
        }
        let raw = r#"{"local":false,"servers":[{"id":"a","url":"http://a","enabled":true,"name":5},{"id":"a","url":"http://dup"},{"id":"local","url":"http://l"},{"id":"env","url":"http://e"},{"id":"c","url":3},{"id":"d","url":"http://d","name":" "}]}"#;
        let file = File::parse(Some(raw.as_bytes()));
        assert_eq!(file.servers.iter().map(|s| (s.url.as_str(), s.enabled, s.name.is_some())).collect::<Vec<_>>(), [("http://a", true, false), ("http://d", false, false)]);
        assert!(!file.local);
    }

    #[test]
    fn connects_to_this_computer_and_every_switched_on_server_in_order() {
        let t = temp();
        assert_eq!(t.save(None, "srv:3301", Some(" orc_abc "), None), Ok(Some("1.0.0".into())));
        t.save(None, "http://box:3301", Some("orc_box"), Some("Box")).unwrap();
        assert_eq!(t.links(), ["This computer: local", "srv:3301: http://srv:3301 orc_abc", "Box: http://box:3301 orc_box"]);
        let raw = std::fs::read_to_string(&t.0.path).unwrap();
        assert!(!raw.contains("orc_"), "no token in the file: {raw}");

        let id = t.servers()[0].id.clone();
        let change = |c| t.0.change(c, |_, _| unreachable!());
        change(ConnectionChange::ServerEnabled { id: id.clone(), enabled: false }).unwrap();
        change(ConnectionChange::Local(false)).unwrap();
        assert_eq!(t.links(), ["Box: http://box:3301 orc_box"]);
        let view = t.0.view(&t.0.file());
        assert!(!view.local && view.servers.len() == 2 && !view.servers[0].enabled);
        assert_eq!(change(ConnectionChange::ServerEnabled { id: "nope".into(), enabled: true }).unwrap_err().0, NOT_SAVED);
        change(ConnectionChange::RemoveServer(id.clone())).unwrap();
        assert_eq!((t.servers().len(), t.0.token(&id)), (1, None));
    }

    #[test]
    fn keeps_the_saved_token_and_needs_one_for_a_new_server() {
        let t = temp();
        t.save(None, "http://srv:3301", Some("orc_abc"), None).unwrap();
        let id = t.servers()[0].id.clone();
        t.0.change(ConnectionChange::ServerEnabled { id: id.clone(), enabled: false }, |_, _| unreachable!()).unwrap();
        // By address or by id it is the same server, switched on, with its token.
        t.save(None, "http://srv:3301", None, None).unwrap();
        assert!(t.servers()[0].enabled && t.servers().len() == 1);
        t.save(Some(&id), "http://srv:4000", None, None).unwrap();
        assert_eq!(t.links()[1], "srv:4000: http://srv:4000 orc_abc");
        assert_eq!(t.save(None, "http://other", None, None), Err(NO_TOKEN.into()));
        assert_eq!(t.save(Some("gone"), "http://other", Some("t"), None), Err(NOT_SAVED.into()));
        t.save(None, "http://box:3301", Some("t"), None).unwrap();
        let second = t.servers()[1].id.clone();
        assert_eq!(t.save(Some(&second), "http://srv:4000", None, None), Err("A server with this address is already saved.".into()));
    }

    #[test]
    fn a_server_that_refuses_is_not_saved() {
        let t = temp();
        let change = ConnectionChange::SaveServer { id: None, url: "box".into(), token: Some("t".into()), name: None };
        assert_eq!(t.0.change(change, |_, _| Err(("no".into(), Some("why".into())))), Err(("no".into(), Some("why".into()))));
        assert!(t.servers().is_empty());
    }

    #[test]
    fn a_token_that_cannot_be_read_asks_for_it_again() {
        let t = temp();
        t.save(None, "box", Some("t"), Some("Box")).unwrap();
        let id = t.servers()[0].id.clone();
        t.0.credentials.delete_account(CREDENTIAL_SERVICE, &id).unwrap();
        assert_eq!(t.links()[1], format!("Box: {UNREADABLE}"));
        // Not even its name is saved without one.
        assert_eq!(t.save(Some(&id), "box", None, Some("New")), Err(NO_TOKEN.into()));
    }

    #[test]
    fn names_are_kept_cleared_and_changed_without_connecting() {
        let t = temp();
        t.save(None, "http://srv:3301", Some("t"), Some("  Home \n server  ")).unwrap();
        let id = t.servers()[0].id.clone();
        let name = || t.servers()[0].name.clone();
        assert_eq!(name().as_deref(), Some("Home server"));
        t.save(Some(&id), "http://srv:4000", None, None).unwrap();
        assert_eq!(name().as_deref(), Some("Home server"));
        t.0.change(ConnectionChange::ServerEnabled { id: id.clone(), enabled: false }, |_, _| unreachable!()).unwrap();
        assert_eq!(t.save(Some(&id), "http://srv:4000", None, Some(&"x".repeat(100))), Ok(None));
        assert_eq!((name().unwrap().len(), t.servers()[0].enabled), (64, false));
        assert_eq!(t.save(Some(&id), "http://srv:4000", None, Some(" ")), Ok(None));
        assert_eq!(name(), None);
        assert_eq!(clean_name(&format!("{}🚀🚀", "a".repeat(63))), Some(format!("{}🚀", "a".repeat(63))));
        assert_eq!(clean_name(&format!("{}🚀", "a".repeat(64))), Some("a".repeat(64)));
    }

    #[test]
    fn refuses_a_name_already_taken() {
        let t = temp();
        t.save(None, "http://a", Some("t"), Some("Work")).unwrap();
        t.save(None, "http://b", Some("t"), None).unwrap();
        let ids: Vec<String> = t.servers().into_iter().map(|s| s.id).collect();
        let taken = Err("Another server is already called \"Work\".".to_owned());
        assert_eq!(t.save(Some(&ids[1]), "http://b", None, Some(" work ")), taken);
        assert_eq!(t.save(None, "http://c", Some("t"), Some("WORK")), taken);
        assert_eq!(t.save(Some(&ids[1]), "http://b", None, Some("this computer")), Err("\"This computer\" is this computer's name; choose another.".into()));
        // Its own name in another case is fine.
        assert_eq!(t.save(Some(&ids[0]), "http://a", None, Some("WORK")), Ok(None));
        assert_eq!(t.servers()[0].name.as_deref(), Some("WORK"));
    }

    #[test]
    fn the_environment_chooses_the_one_daemon_for_a_run() {
        let mut t = temp();
        t.save(None, "http://a", Some("t"), None).unwrap();
        t.0.env = Some(("box:3301".into(), "secret".into()));
        assert_eq!(t.links(), ["box:3301: http://box:3301 secret"]);
        assert_eq!(t.0.view(&t.0.file()).from_env.as_deref(), Some("http://box:3301"));
        assert!(t.save(None, "http://b", Some("t"), None).unwrap_err().starts_with("ORC_REMOTE_URL chose the server for this run"));
        t.0.env = Some(("ftp://x".into(), String::new()));
        assert_eq!(t.links(), ["ORC_REMOTE_URL: ORC_REMOTE_URL: The address must start with http:// or https://."]);
        assert_eq!(t.0.view(&t.0.file()).from_env.as_deref(), Some(""));
    }
}
