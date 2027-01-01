//! `POST /api/v1/projects/initialize`: makes a folder a Git repository with a
//! first commit, so that it can be registered as a project.
//!
//! Ported from the Go daemon (`InitializeRepository` in
//! `backend/internal/service/project/service.go`), with its route, JSON shapes
//! and error codes. Unlike it:
//!
//! - the commit is the user's where Git knows who they are, and the branch is
//!   their `init.defaultBranch` (else `main`);
//! - `createId` (telling a retry from a second create) is not supported.
//!
//! What fails is undone: a folder made here goes again, and a folder that was
//! there loses only the `.git` made here.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::envelope::ApiError;
use crate::projects::{Projects, is_dir, normalize_path, same_folder};
use crate::{clone, git};

/// Long enough for a folder with many files.
const SETUP_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// Most nested repositories an error names.
const MAX_NESTED: usize = 10;

/// `InitializeRepositoryInput` in the Go OpenAPI spec.
#[derive(Debug, Default, Deserialize)]
pub struct InitializeInput {
    #[serde(default)]
    path: String,
    /// Make the folder, which must not exist yet.
    #[serde(default)]
    create: bool,
}

impl Projects {
    /// The folder's normalised path once it has its first commit.
    async fn initialize(&self, input: InitializeInput) -> Result<PathBuf, ApiError> {
        let path = normalize_path(&input.path, std::env::home_dir())?;
        // Before anything is made, so a refusal leaves no folders behind.
        clone::check_destination_safety(&path, std::env::home_dir().as_deref(), &self.orc_home)?;

        let _guard = self.add_lock.lock().await;
        if input.create {
            create_folder(&path)?;
            let made = set_up(&path, true).await;
            if made.is_err() {
                remove(&path).await;
            }
            return made.map(|()| path);
        }

        if !is_dir(&path) {
            return Err(
                ApiError::bad_request("INVALID_PATH", "Selected path must be a folder")
                    .with_details(json!({ "path": path.to_string_lossy() })),
            );
        }
        let plain = is_plain(&path).await?;
        refuse_nested(&path).await?;
        let made = set_up(&path, plain).await;
        if made.is_err() && plain {
            remove(&path.join(".git")).await;
        }
        made.map(|()| path)
    }
}

/// Whether the folder has no repository of its own; `false` when it has one
/// that lacks a commit. Others are refused.
async fn is_plain(path: &Path) -> Result<bool, ApiError> {
    let (bare, top_level, head) = tokio::join!(
        git::output(path, &["rev-parse", "--is-bare-repository"]),
        git::output(path, &["rev-parse", "--show-toplevel"]),
        git::output(path, &["rev-parse", "--verify", "HEAD"]),
    );
    let details = json!({ "path": path.to_string_lossy() });
    if bare.as_deref() == Some("true") {
        return Err(ApiError::bad_request(
            "PROJECT_BARE_REPOSITORY",
            "Selected folder must be a non-bare Git repository or a plain folder.",
        )
        .with_details(details));
    }
    if top_level.is_some_and(|top| same_folder(Path::new(&top), path)) {
        if head.is_some() {
            return Err(ApiError::conflict(
                "PROJECT_ALREADY_INITIALIZED",
                "This repository already has commits.",
            )
            .with_details(details));
        }
        return Ok(false);
    }
    // Never touch a repository that git cannot read: the undo would remove it.
    if std::fs::symlink_metadata(path.join(".git")).is_ok() {
        return Err(ApiError::bad_request(
            "UNSUPPORTED_GIT_REPO",
            "Selected folder contains Git metadata that orc could not inspect.",
        )
        .with_details(details));
    }
    Ok(true)
}

/// Repositories inside the folder would be committed as links to nowhere.
async fn refuse_nested(path: &Path) -> Result<(), ApiError> {
    let root = path.to_path_buf();
    let nested = tokio::task::spawn_blocking(move || nested_repositories(&root))
        .await
        .unwrap_or_default();
    if nested.is_empty() {
        return Ok(());
    }
    Err(ApiError::bad_request(
        "PROJECT_NESTED_GIT_REPOSITORY",
        format!(
            "This folder contains other Git repositories ({}). Add one of them instead.",
            nested.join(", ")
        ),
    )
    .with_details(json!({ "path": path.to_string_lossy(), "nestedRepositories": nested })))
}

/// Relative paths, with `/`. Links are not followed, and a folder that cannot
/// be read is left for `git add` to complain about.
fn nested_repositories(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        if folder != root && std::fs::symlink_metadata(folder.join(".git")).is_ok() {
            let inside = folder.strip_prefix(root).unwrap_or(&folder);
            found.push(inside.to_string_lossy().replace('\\', "/"));
            if found.len() == MAX_NESTED {
                break;
            }
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) && entry.file_name() != ".git" {
                folders.push(entry.path());
            }
        }
    }
    found.sort();
    found
}

fn create_folder(path: &Path) -> Result<(), ApiError> {
    let failed = |e: std::io::Error| {
        ApiError::bad_request(
            "PROJECT_FOLDER_CREATE_FAILED",
            format!("orc could not create the project folder: {e}"),
        )
        .with_details(json!({ "path": path.to_string_lossy() }))
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    // Not `create_dir_all`: a folder that exists is not ours to undo.
    std::fs::create_dir(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => {
            ApiError::conflict("PATH_EXISTS", "A folder with this name already exists.")
                .with_details(json!({ "path": path.to_string_lossy() }))
        }
        _ => failed(e),
    })
}

/// `git init` where `init`, then a commit of everything not ignored.
async fn set_up(path: &Path, init: bool) -> Result<(), ApiError> {
    if init {
        let mut args = Vec::new();
        if !configured(path, "init.defaultBranch").await {
            args.extend(["-c", "init.defaultBranch=main"]);
        }
        args.extend(["init", "-q"]);
        step(
            path,
            &args,
            "GIT_INIT_FAILED",
            "Could not initialize a Git repository in this folder",
        )
        .await?;
    }
    step(
        path,
        &["-c", "core.safecrlf=false", "add", "-A"],
        "GIT_ADD_FAILED",
        "Could not stage files for the initial commit",
    )
    .await?;
    // Nobody is there to unlock a signing key.
    let mut args = vec!["-c", "commit.gpgsign=false"];
    if !configured(path, "user.name").await {
        args.extend(["-c", "user.name=orc"]);
    }
    if !configured(path, "user.email").await {
        args.extend(["-c", "user.email=orcd@example.invalid"]);
    }
    args.extend(["commit", "-q", "--allow-empty", "-m", "initial commit"]);
    step(
        path,
        &args,
        "INITIAL_COMMIT_FAILED",
        "Could not create the initial commit",
    )
    .await
}

async fn configured(path: &Path, key: &str) -> bool {
    git::output(path, &["config", key])
        .await
        .is_some_and(|v| !v.is_empty())
}

async fn step(path: &Path, args: &[&str], code: &'static str, what: &str) -> Result<(), ApiError> {
    git::run(path, args, SETUP_TIMEOUT)
        .await
        .map(drop)
        .map_err(|e| {
            let why: Vec<&str> = e
                .lines()
                .filter(|l| !l.starts_with("warning:") && !l.starts_with("hint:"))
                .take(3)
                .collect();
            ApiError::bad_request(code, format!("{what}: {}", why.join(" ")))
                .with_details(json!({ "error": e }))
        })
}

/// Undoes a failed setup. A git that was just ended may hold its files a moment longer.
async fn remove(path: &Path) {
    for _ in 0..5 {
        match clone::remove_dir(path.to_path_buf()).await {
            Ok(()) => return,
            Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
        }
    }
    tracing::warn!(path = %path.display(), "could not remove a failed repository setup");
}

pub async fn handler(
    State(projects): State<Arc<Projects>>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let input = serde_json::from_slice(&body).map_err(|e| ApiError::invalid_json(&e))?;
    // In its own task: a client that goes away must not leave it half done.
    let path = tokio::spawn(async move { projects.initialize(input).await })
        .await
        .map_err(|e| ApiError::internal("GIT_INIT_FAILED", format!("Setup failed: {e}")))??;
    Ok(Json(json!({ "path": path.to_string_lossy() })))
}
