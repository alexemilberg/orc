//! What the daemon says of a chat's worktree, its edits and its pull requests, and the words for it
//! (`shared/bridge.ts`, `lib/workspace-git.ts`).

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::api::{Api, ApiError, ApiResult, enc};
use crate::wire::{BaseRef, ImageContent};

macro_rules! wire {
    ($($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $field:ident: $ty:ty,)* })*) => {
        $($(#[$m])*
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default, rename_all = "camelCase")]
        pub struct $name { $($(#[$fm])* pub $field: $ty,)* })*
    };
}

wire! {
    GitFile { path: String, old_path: Option<String>, status: String, additions: i64, deletions: i64, }
    GitCommit { sha: String, subject: String, author: String, at: String, additions: i64, deletions: i64, }
    Git { base: Option<BaseRef>, files: Vec<GitFile>, files_total: usize, commits: Vec<GitCommit>, commits_total: usize, }
    CommitDetail {
        author: String, at: String, body: String, merge: bool, additions: i64, deletions: i64, files: Vec<GitFile>, files_total: usize,
    }
    /// A file in git, before and after. No status: it has no change.
    FileChange { status: Option<String>, old_text: Option<String>, new_text: Option<String>, omitted: bool, }
    /// One edit an agent made to a file, or git's change to it.
    Edit { activity_id: String, at: String, status: String, old_text: Option<String>, new_text: Option<String>, omitted: bool, }
    Edits { edits: Vec<Edit>, }
    Files { files: Vec<String>, files_total: usize, }
    /// A file as it is now; `omitted` when it is binary or too large.
    FileText { text: Option<String>, image: Option<ImageContent>, omitted: bool, }
    Check { name: String, status: String, }
    Checks { state: String, checks: Vec<Check>, }
    Review { decision: String, }
    Mergeability { state: String, }
    Pull {
        url: String, host: String, repo: String, number: i64, title: String, state: String, author: String, source_branch: String, target_branch: String,
        additions: i64, deletions: i64, ci: Checks, review: Review, mergeability: Mergeability,
    }
    Problem { message: String, }
    Pulls { prs: Vec<Pull>, problem: Option<Problem>, }
}

impl Api {
    pub fn workspace_git(&self, chat: &str) -> ApiResult<Git> {
        self.read_session(chat, "GET", "/workspace/git", None)
    }

    pub fn workspace_change(&self, chat: &str, path: &str) -> ApiResult<FileChange> {
        self.read_session(chat, "GET", &format!("/workspace/git/file?path={}", enc(path)), None)
    }

    pub fn commit(&self, chat: &str, sha: &str) -> ApiResult<CommitDetail> {
        self.read_session(chat, "GET", &format!("/workspace/git/commit?sha={}", enc(sha)), None)
    }

    pub fn commit_change(&self, chat: &str, sha: &str, path: &str) -> ApiResult<FileChange> {
        self.read_session(chat, "GET", &format!("/workspace/git/commit/file?sha={}&path={}", enc(sha), enc(path)), None)
    }

    pub fn workspace_files(&self, chat: &str) -> ApiResult<Files> {
        self.read_session(chat, "GET", "/workspace/files", None)
    }

    pub fn workspace_file(&self, chat: &str, path: &str) -> ApiResult<FileText> {
        self.read_session(chat, "GET", &format!("/workspace/file?path={}", enc(path)), None)
    }

    /// Saves `text` if the file still holds `base`; `FILE_CHANGED` when it does not.
    pub fn save_workspace_file(&self, chat: &str, path: &str, base: &str, text: &str) -> ApiResult<FileText> {
        self.read_session(chat, "PUT", &format!("/workspace/file?path={}", enc(path)), Some(&json!({ "baseText": base, "text": text })))
    }

    /// The agent's edits to a file, in one turn or the whole chat.
    pub fn file_edits(&self, chat: &str, path: &str, turn: Option<&str>) -> ApiResult<Edits> {
        let turn = turn.map(|t| format!("&turnId={}", enc(t))).unwrap_or_default();
        self.read_session(chat, "GET", &format!("/conversation/file-diff?path={}{turn}", enc(path)), None)
    }

    /// A chat's pull requests as stored, or as the code hosts have them now.
    pub fn pulls(&self, chat: &str, refresh: bool) -> ApiResult<Pulls> {
        self.read_session(chat, "GET", if refresh { "/pr?refresh=true" } else { "/pr" }, None)
    }

    pub fn attach_pull(&self, chat: &str, link: &str) -> ApiResult<Pulls> {
        self.read_session(chat, "POST", "/pr", Some(&json!({ "pr": link })))
    }

    pub fn detach_pull(&self, chat: &str, url: &str) -> ApiResult<Pulls> {
        self.read_session(chat, "DELETE", &format!("/pr?url={}", enc(url)), None)
    }
}

pub fn short_sha(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

/// The base as a reader names it: `origin/main`, `main`, or a short commit.
pub fn base_label(base: &BaseRef) -> String {
    if base.name == "refs/remotes/origin/HEAD" {
        return "the default branch".into();
    }
    let name = base.name.strip_prefix("refs/heads/").or_else(|| base.name.strip_prefix("refs/remotes/"));
    name.unwrap_or_else(|| short_sha(&base.sha)).to_owned()
}

pub fn git_error(error: &ApiError) -> String {
    match error.code.as_str() {
        "ROUTE_NOT_FOUND" => "This chat's server runs an older orc that cannot show this. Update that server to see it.".into(),
        _ => error.message.clone(),
    }
}

impl Edit {
    /// Why a file git calls changed has no changed lines to show.
    pub fn unchanged_note(&self) -> &'static str {
        match self.status.as_str() {
            "added" => "The new file is empty.",
            "deleted" => "The deleted file was empty.",
            _ if self.old_text != self.new_text => "Only the line endings or the final newline differ.",
            _ => "The text is the same: only the file's name or mode changed.",
        }
    }
}

impl FileChange {
    /// As one edit; None when the file has no change.
    pub fn into_edit(self) -> Option<Edit> {
        let status = match (&self.old_text, &self.new_text) {
            _ if self.omitted => self.status?,
            _ if self.status.is_none() => return None,
            (None, _) => "added".into(),
            (_, None) => "deleted".into(),
            _ => "modified".into(),
        };
        Some(Edit { activity_id: "git".into(), at: String::new(), status, old_text: self.old_text, new_text: self.new_text, omitted: self.omitted })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(status: &str, old: Option<&str>, new: Option<&str>) -> Edit {
        FileChange { status: Some(status.into()), old_text: old.map(Into::into), new_text: new.map(Into::into), omitted: false }.into_edit().unwrap()
    }

    #[test]
    fn names_the_base() {
        let label = |name: &str| base_label(&BaseRef { name: name.into(), sha: "0123456789abcdef".into() });
        assert_eq!(["refs/remotes/origin/main", "refs/heads/feat/x", "refs/remotes/origin/HEAD", "0123456789abcdef"].map(label), ["origin/main", "feat/x", "the default branch", "0123456"]);
    }

    #[test]
    fn a_change_is_one_edit_and_says_why_it_shows_no_lines() {
        assert_eq!(FileChange::default().into_edit(), None);
        assert_eq!(change("untracked", None, Some("x")).status, "added");
        assert_eq!(change("added", None, Some("")).unchanged_note(), "The new file is empty.");
        assert_eq!(change("deleted", Some(""), None).unchanged_note(), "The deleted file was empty.");
        assert!(change("modified", Some("x\r\n"), Some("x\n")).unchanged_note().contains("line endings"));
        assert!(change("renamed", Some("x"), Some("x")).unchanged_note().contains("name or mode"));
        let kept = FileChange { status: Some("modified".into()), omitted: true, ..Default::default() }.into_edit().unwrap();
        assert_eq!((kept.status.as_str(), kept.omitted), ("modified", true));
    }

    #[test]
    fn an_older_server_is_named() {
        assert!(git_error(&ApiError::new("ROUTE_NOT_FOUND", "no such route")).contains("older orc"));
        assert_eq!(git_error(&ApiError::new("WORKTREE_MISSING", "This chat has no worktree.")), "This chat has no worktree.");
    }
}
