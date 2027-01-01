//! Updates from the repository's `orc-rune-v*` releases (`main/updater.ts`, `main/update-feed.ts`): looks for a newer
//! one, downloads its installer and checks it against the release's own hash. It installs as orc quits.
//!
//! The repository is baked in when the app is built (`ORC_RELEASE_REPO`); without it this stays off.

use std::cmp::Ordering;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use base64::Engine;
use rune::Tx;
use serde::Deserialize;

use super::{app_version, now_iso, tray};
use crate::api::{Api, enc};
use crate::app::App;
use crate::prefs::app_dir;

const FIRST_CHECK: u64 = 15_000;
const CHECK_EVERY: u64 = 4 * 60 * 60 * 1000;
const LOG_LIMIT: u64 = 1024 * 1024;
/// Off: a new version is only told of, until the user asks for it.
const AUTO: &str = "orc.auto-update";
/// Apart from the Electron app's `orc-v`, so that neither app offers the other's releases.
const TAG_PREFIX: &str = "orc-rune-v";
/// What electron-builder names the Windows feed; a release without it has no installer to offer.
const FEED: &str = "latest.yml";

/// The updater's state (`UpdatePhase` in `shared/bridge.ts`).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Update {
    /// A development run, or a build that knows no release repository.
    #[default]
    Unsupported,
    Idle { checked_at: Option<String> },
    Checking,
    /// Found, and not downloaded: the user wants to be asked.
    Available { version: String },
    Downloading { version: String, percent: u32 },
    Ready { version: String },
    Error { message: String },
}

#[derive(Default)]
pub struct State {
    phase: Update,
    installer: Option<PathBuf>,
    /// Start the new version once it is installed.
    restart: bool,
}

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

#[derive(Debug, PartialEq)]
struct Version<'a> {
    core: [u64; 3],
    pre: Vec<&'a str>,
}

fn version(raw: &str) -> Option<Version<'_>> {
    let number = |s: &str| if s.len() > 1 && s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) { None } else { s.parse().ok() };
    let (core, pre) = raw.split_once('-').map_or((raw, None), |(c, p)| (c, Some(p)));
    let parts: Vec<u64> = core.split('.').map(number).collect::<Option<_>>()?;
    let pre: Vec<&str> = pre.map_or(vec![], |p| p.split('.').collect());
    let plain = |s: &&str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    Some(Version { core: parts.try_into().ok()?, pre }).filter(|v| v.pre.iter().all(plain))
}

/// Semantic versioning's order: a prerelease comes before its release.
fn compare(a: &Version, b: &Version) -> Ordering {
    let part = |x: &str, y: &str| match (x.parse::<u64>(), y.parse::<u64>()) {
        (Ok(x), Ok(y)) => x.cmp(&y),
        (Ok(_), Err(_)) => Ordering::Less,
        (Err(_), Ok(_)) => Ordering::Greater,
        _ => x.cmp(y),
    };
    a.core.cmp(&b.core).then_with(|| match (a.pre.is_empty(), b.pre.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        _ => a.pre.iter().zip(&b.pre).map(|(x, y)| part(x, y)).find(|o| o.is_ne()).unwrap_or(a.pre.len().cmp(&b.pre.len())),
    })
}

/// The newest release after `current` that has an installer. Prereleases are only for a prerelease build.
fn newest<'a>(releases: &'a [Release], current: &str) -> Option<&'a str> {
    let current = version(current)?;
    let early = !current.pre.is_empty();
    let offered = releases.iter().filter(|r| !r.draft && (early || !r.prerelease) && r.assets.iter().any(|a| a.name == FEED));
    let newer = offered.filter_map(|r| version(r.tag_name.strip_prefix(TAG_PREFIX)?)).filter(|v| (early || v.pre.is_empty()) && compare(v, &current).is_gt());
    let best = newer.max_by(compare)?;
    releases.iter().filter_map(|r| r.tag_name.strip_prefix(TAG_PREFIX)).find(|t| version(t).as_ref() == Some(&best))
}

fn is_repo(value: &str) -> bool {
    let plain = |s: &str, more: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c));
    value.split_once('/').is_some_and(|(owner, name)| plain(owner, "-") && plain(name, "._-"))
}

/// The installer a feed names and its SHA-512, from the feed's top-level `path` and `sha512`.
fn read_feed(feed: &str) -> Result<(String, Vec<u8>), String> {
    let field = |name: &str| feed.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(':')).map(|v| v.trim().trim_matches(['\'', '"']));
    let file = field("path").filter(|f| f.ends_with(".exe") && !f.starts_with('.') && !f.contains(['/', '\\', ':']));
    let hash = field("sha512").and_then(|h| base64::engine::general_purpose::STANDARD.decode(h).ok()).filter(|h| h.len() == 64);
    match (file, hash) {
        (Some(file), Some(hash)) => Ok((file.to_owned(), hash)),
        _ => Err("The release's update file could not be read".into()),
    }
}

/// Copies a download to `path`, which exists only if it is what the release says. `progress` gets the bytes so far.
fn save_verified(from: &mut dyn Read, path: &Path, hash: &[u8], mut progress: impl FnMut(u64)) -> Result<(), String> {
    let part = path.with_extension("part");
    let result = (|| {
        let mut out = std::fs::File::create(&part).map_err(|e| e.to_string())?;
        let mut seen = ring::digest::Context::new(&ring::digest::SHA512);
        let (mut buffer, mut done) = (vec![0; 128 * 1024], 0);
        loop {
            let n = from.read(&mut buffer).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            seen.update(&buffer[..n]);
            out.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
            done += n as u64;
            progress(done);
        }
        out.sync_all().map_err(|e| e.to_string())?;
        if seen.finish().as_ref() != hash {
            return Err("The downloaded update does not match its release's hash".into());
        }
        std::fs::rename(&part, path).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        std::fs::remove_file(&part).ok();
    }
    result
}

fn repo() -> Option<&'static str> {
    option_env!("ORC_RELEASE_REPO").filter(|r| cfg!(windows) && is_repo(r) && version(app_version()).is_some())
}

fn folder() -> PathBuf {
    app_dir().join("updater")
}

fn log(line: &str) {
    let path = folder().join("updater.log");
    std::fs::create_dir_all(folder()).ok();
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_LIMIT) {
        std::fs::remove_file(&path).ok();
    }
    if let Ok(mut f) = std::fs::File::options().create(true).append(true).open(path) {
        writeln!(f, "{} {line}", now_iso()).ok();
    }
}

pub fn update(app: &App) -> Update {
    app.platform.updater.phase.clone()
}

fn set(app: &mut App, phase: Update) {
    let changed = std::mem::discriminant(&phase) != std::mem::discriminant(&app.platform.updater.phase);
    if changed {
        log(&format!("orc-rune {}: {phase:?}", app_version()));
    }
    app.platform.updater.phase = phase;
    if changed {
        tray::refresh(app);
    }
}

/// Checks soon after the start, then every few hours.
pub fn start(app: &mut App) {
    if repo().is_none() {
        return;
    }
    set(app, Update::Idle { checked_at: None });
    app.after(FIRST_CHECK, |app, _| check_and_repeat(app));
}

fn check_and_repeat(app: &mut App) {
    check_for_updates(app);
    app.after(CHECK_EVERY, |app, _| check_and_repeat(app));
}

/// Whether a new version downloads on its own.
pub fn auto_update(app: &App) -> bool {
    app.prefs.get(AUTO).unwrap_or(true)
}

pub fn set_auto_update(app: &mut App, on: bool) {
    super::save_choice(app, AUTO, on);
    if on {
        download_update(app);
    }
}

pub fn check_for_updates(app: &mut App) {
    let Some(repo) = repo() else { return };
    if matches!(app.platform.updater.phase, Update::Checking | Update::Downloading { .. } | Update::Ready { .. }) {
        return;
    }
    set(app, Update::Checking);
    app.spawn(
        move |api| check(api, repo),
        |app, found: Result<Option<String>, String>, _| match found {
            Ok(Some(version)) => {
                set(app, Update::Available { version });
                if auto_update(app) {
                    download_update(app);
                }
            }
            Ok(None) => set(app, Update::Idle { checked_at: Some(now_iso()) }),
            Err(e) => failed(app, &e),
        },
    );
}

/// Fetches the version the last check found.
pub fn download_update(app: &mut App) {
    let (Some(repo), Update::Available { version }) = (repo(), app.platform.updater.phase.clone()) else { return };
    set(app, Update::Downloading { version: version.clone(), percent: 0 });
    let handle = app.handle.clone();
    let report = move |phase: Update| handle.update(move |app, _| set(app, phase));
    let wanted = version.clone();
    app.spawn(
        move |api| download(api, repo, &wanted, &report),
        move |app, res: Result<PathBuf, String>, _| match res {
            Ok(installer) => {
                app.platform.updater.installer = Some(installer);
                set(app, Update::Ready { version });
            }
            Err(e) => failed(app, &e),
        },
    );
}

fn failed(app: &mut App, e: &str) {
    set(app, Update::Error { message: e.lines().next().filter(|l| !l.is_empty()).unwrap_or("The update failed.").into() });
}

fn get(api: &Api, url: &str, what: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    let res = api.http().get(url).header("User-Agent", "orc-updater").call().map_err(|e| e.to_string())?;
    if res.status().is_success() { Ok(res) } else { Err(format!("GitHub answered {} for {what}", res.status().as_u16())) }
}

/// The newer version, if there is one.
fn check(api: &Api, repo: &str) -> Result<Option<String>, String> {
    let list = get(api, &format!("https://api.github.com/repos/{repo}/releases?per_page=50"), "the release list")?;
    let releases: Vec<Release> = serde_json::from_reader(list.into_body().into_reader()).map_err(|e| e.to_string())?;
    Ok(newest(&releases, app_version()).map(str::to_owned))
}

fn download(api: &Api, repo: &str, version: &str, report: &dyn Fn(Update)) -> Result<PathBuf, String> {
    let base = format!("https://github.com/{repo}/releases/download/{}", enc(&format!("{TAG_PREFIX}{version}")));
    let feed = get(api, &format!("{base}/{FEED}"), "the update file")?.into_body().read_to_string().map_err(|e| e.to_string())?;
    let (file, hash) = read_feed(&feed)?;

    let step = |percent| report(Update::Downloading { version: version.to_owned(), percent });
    let res = get(api, &format!("{base}/{}", enc(&file)), "the update")?;
    let size = res.body().content_length().unwrap_or(0);
    std::fs::create_dir_all(folder()).map_err(|e| e.to_string())?;
    let path = folder().join(&file);
    let mut shown = 0;
    save_verified(&mut res.into_body().into_reader(), &path, &hash, |done| {
        let percent = (done * 100).checked_div(size).unwrap_or(0).min(100) as u32;
        if percent > shown {
            shown = percent;
            step(percent);
        }
    })?;
    Ok(path)
}

/// Quits, installs the downloaded update and starts the new version.
pub fn install_update(app: &mut App, tx: &mut Tx) {
    if matches!(app.platform.updater.phase, Update::Ready { .. }) {
        app.platform.updater.restart = true;
        tx.quit();
    }
}

/// The installer to run once the daemons have stopped, as it replaces them too: silent, and starting the new
/// version only when that was asked for.
pub fn installer(app: &mut App) -> Option<Command> {
    let state = &mut app.platform.updater;
    let mut command = Command::new(state.installer.take()?);
    command.args(["--updated", "/S"]);
    if state.restart {
        command.arg("--force-run");
    }
    Some(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, assets: &[&str]) -> Release {
        Release { tag_name: tag.into(), assets: assets.iter().map(|a| Asset { name: (*a).into() }).collect(), ..Default::default() }
    }

    #[test]
    fn orders_versions() {
        let all = ["1.0.0-alpha", "1.0.0-alpha.1", "1.0.0-alpha.beta", "1.0.0-beta.2", "1.0.0-beta.11", "1.0.0", "1.0.1", "1.10.0"];
        for w in all.windows(2) {
            assert!(compare(&version(w[0]).unwrap(), &version(w[1]).unwrap()).is_lt(), "{w:?}");
        }
        for bad in ["", "1.0", "01.0.0", "1.0.0-", "1.0.0-a..b", "v1.0.0", "1.0.0+x", "dev"] {
            assert_eq!(version(bad), None, "{bad}");
        }
    }

    #[test]
    fn picks_the_newest_release_it_can_install() {
        let mut all = vec![release("orc-rune-v1.1.0", &[FEED]), release("orc-rune-v1.3.0", &["latest-linux.yml"]), release("orc-rune-v1.2.0", &[FEED]), release("orc-v9.0.0", &[FEED]), release("orc-rune-v1.4.0-rc.1", &[FEED])];
        all.push(Release { draft: true, ..release("orc-rune-v2.0.0", &[FEED]) });
        all.push(Release { prerelease: true, ..release("orc-rune-v1.9.0", &[FEED]) });
        assert_eq!(newest(&all, "1.0.0"), Some("1.2.0"));
        assert_eq!(newest(&all, "1.2.0"), None);
        assert_eq!(newest(&all[..5], "1.4.0-rc.0"), Some("1.4.0-rc.1"));
        assert_eq!(newest(&all, "dev"), None);
    }

    #[test]
    fn repositories_and_feeds_are_checked() {
        assert!(is_repo("a-b/c.d_e") && !is_repo("a") && !is_repo("a/b/c") && !is_repo("a/b?x"));
        let hash = base64::engine::general_purpose::STANDARD.encode([7; 64]);
        let feed = |path: &str| format!("version: 1.2.0\nfiles:\n  - url: other.exe\n    sha512: bad\npath: {path}\nsha512: {hash}\n");
        assert_eq!(read_feed(&feed("orc setup.exe")), Ok(("orc setup.exe".into(), vec![7; 64])));
        for bad in ["../x.exe", "a\\b.exe", "C:x.exe", "x.msi", ""] {
            assert!(read_feed(&feed(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_download_that_does_not_match_is_dropped() {
        let path = std::env::temp_dir().join(format!("orc-update-{}.exe", crate::platform::random_hex(8)));
        let hash = ring::digest::digest(&ring::digest::SHA512, b"installer");
        let mut seen = 0;
        assert!(save_verified(&mut b"tampered!".as_slice(), &path, hash.as_ref(), |_| {}).unwrap_err().contains("does not match"));
        assert!(!path.exists() && !path.with_extension("part").exists());
        save_verified(&mut b"installer".as_slice(), &path, hash.as_ref(), |n| seen = n).unwrap();
        assert_eq!((std::fs::read(&path).unwrap(), seen), (b"installer".to_vec(), 9));
        std::fs::remove_file(path).ok();
    }
}
