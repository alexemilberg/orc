//! The file tools of a bot. Codex's own come with a terminal, so a bot gets
//! these instead (see [`crate::bot`]): they read, write and search its folder,
//! read the files the user attached, and reach nothing else.

use std::path::{Path, PathBuf};

use orc_claude::fence::within;
use serde_json::{Value, json};

use crate::chat;

pub const READ: &str = "read_file";
pub const WRITE: &str = "write_file";
pub const EDIT: &str = "edit_file";
pub const LIST: &str = "list_files";
pub const SEARCH: &str = "search_files";

const REFUSED: &str = "Files can only be used in this bot's own folder (the working directory); \
    files the user attached can be read too.";

/// The most a call lists or finds, in lines and in characters. Codex cuts
/// long tool results without saying what is missing.
const MAX_LINES: usize = 300;
const MAX_CHARS: usize = 20_000;
/// How much of a line that matches is shown.
const MAX_LINE_CHARS: usize = 300;
/// How many files and folders a call looks at.
const MAX_WALKED: usize = 20_000;
/// The largest file that is edited or searched.
const MAX_TEXT_BYTES: u64 = 20 * 1024 * 1024;

pub fn is_file_tool(tool: &str) -> bool {
    [READ, WRITE, EDIT, LIST, SEARCH].contains(&tool)
}

/// The tools as `thread/start`'s `dynamicTools`. Codex keeps them with the
/// conversation: a bot made today never sees a change to this list, so
/// [`call`] must go on answering every tool and argument that was ever here.
pub fn tools() -> Value {
    let tool = |name: &str, description: &str, properties: Value, required: &[&str]| {
        json!({
            "type": "function", "name": name, "description": description,
            "inputSchema": {
                "type": "object", "properties": properties, "required": required,
                "additionalProperties": false,
            },
        })
    };
    let text = |description: &str| json!({ "type": "string", "description": description });
    let path = || text("The file's path, relative to your folder or absolute");
    let folder = || text("Look only in this folder or file (default: your whole folder)");
    let names = || {
        text(
            "Only files whose name matches, such as *.md; with a / it is matched against the whole path, where ** stands for any folders",
        )
    };
    json!([
        tool(
            READ,
            "Reads a file in your folder, or one the user attached: text, or an image. \
             A long text comes in parts; the end of each says how to get the next.",
            json!({
                "path": path(),
                "part": { "type": "integer", "minimum": 1, "description": "Which part of a long text (default 1)" },
            }),
            &["path"],
        ),
        tool(
            WRITE,
            "Writes a text file in your folder, with any folders it needs. It replaces a file that is there.",
            json!({ "path": path(), "content": text("The file's whole text") }),
            &["path", "content"],
        ),
        tool(
            EDIT,
            "Replaces a piece of text in a file in your folder. The old text must be in the file \
             exactly once, unless replace_all is set.",
            json!({
                "path": path(),
                "old_text": text("The text to replace, exactly as it is in the file"),
                "new_text": text("What to put there"),
                "replace_all": { "type": "boolean", "description": "Replace it everywhere (default false)" },
            }),
            &["path", "old_text", "new_text"],
        ),
        tool(
            LIST,
            "Lists the files in your folder and the folders in it.",
            json!({ "folder": folder(), "name": names() }),
            &[],
        ),
        tool(
            SEARCH,
            "Finds the lines that contain a text, in the files in your folder. Upper and lower case count as the same.",
            json!({ "text": text("What to look for, as plain text"), "folder": folder(), "name": names() }),
            &["text"],
        ),
    ])
}

/// Answers a call of one of [`tools`], as `item/tool/call` wants it. `home`
/// is the bot's folder, `files` the attached ones.
pub fn call(tool: &str, arguments: &Value, home: &Path, files: Option<&Path>) -> Value {
    let at = Places { home, files };
    let answer = match tool {
        READ => at.read(arguments),
        WRITE => at.write(arguments).map(said),
        EDIT => at.edit(arguments).map(said),
        LIST => at.list(arguments).map(said),
        SEARCH => at.search(arguments).map(said),
        other => Err(format!("There is no tool called {other}.")),
    };
    chat::tool_answer(answer)
}

fn said(text: String) -> Value {
    json!({ "type": "inputText", "text": text })
}

fn argument<'a>(arguments: &'a Value, name: &str) -> Result<&'a str, String> {
    arguments[name]
        .as_str()
        .ok_or_else(|| format!("{name} is missing."))
}

struct Places<'a> {
    home: &'a Path,
    files: Option<&'a Path>,
}

impl Places<'_> {
    /// Where `path` is, if the bot may read there.
    fn readable(&self, path: &str) -> Result<PathBuf, String> {
        let inside = |dir: &Path| within(path, self.home, dir);
        if !path.is_empty() && (inside(self.home) || self.files.is_some_and(inside)) {
            Ok(self.home.join(path))
        } else {
            Err(REFUSED.into())
        }
    }

    /// Where `path` is, if the bot may write there.
    fn writable(&self, path: &str) -> Result<PathBuf, String> {
        if !path.is_empty() && within(path, self.home, self.home) {
            Ok(self.home.join(path))
        } else {
            Err(REFUSED.into())
        }
    }

    /// A path as the bot can give it back: in its folder, from there.
    fn shown(&self, path: &Path) -> String {
        let path = path.strip_prefix(self.home).unwrap_or(path);
        path.to_string_lossy().replace('\\', "/")
    }

    fn read(&self, arguments: &Value) -> Result<Value, String> {
        let path = self.readable(argument(arguments, "path")?)?;
        chat::open(&path, arguments["part"].as_u64().unwrap_or(1).max(1))
    }

    fn write(&self, arguments: &Value) -> Result<String, String> {
        let path = self.writable(argument(arguments, "path")?)?;
        let content = argument(arguments, "content")?;
        if path.is_dir() {
            return Err("That is a folder.".into());
        }
        let there = path.exists();
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, content));
        written.map_err(|e| format!("The file could not be written: {e}"))?;
        let did = if there { "Replaced" } else { "Wrote" };
        Ok(format!("{did} {}.", self.shown(&path)))
    }

    fn edit(&self, arguments: &Value) -> Result<String, String> {
        let path = self.writable(argument(arguments, "path")?)?;
        let mut old = argument(arguments, "old_text")?.to_string();
        let mut new = argument(arguments, "new_text")?.to_string();
        let everywhere = arguments["replace_all"] == true;
        if old.is_empty() {
            return Err("old_text is empty. Use write_file for a new file.".into());
        }
        if !path.is_file() {
            return Err("There is no such file.".into());
        }
        let text =
            text_of(&path).ok_or("The file can't be edited: it is not text, or too large.")?;
        // A file with Windows line endings, given back without them.
        if !text.contains(&old) && text.contains("\r\n") {
            let windows = |t: &str| t.replace("\r\n", "\n").replace('\n', "\r\n");
            (old, new) = (windows(&old), windows(&new));
        }
        let found = text.matches(&old).count();
        match found {
            0 => {
                return Err(
                    "old_text is not in the file. Read it again and copy it exactly.".into(),
                );
            }
            1 => {}
            _ if everywhere => {}
            _ => {
                return Err(format!(
                    "old_text is in the file {found} times. Give more of the text around it, or set replace_all."
                ));
            }
        }
        std::fs::write(&path, text.replace(&old, &new))
            .map_err(|e| format!("The file could not be written: {e}"))?;
        let places = if found == 1 { "place" } else { "places" };
        Ok(format!(
            "Changed {} in {found} {places}.",
            self.shown(&path)
        ))
    }

    fn list(&self, arguments: &Value) -> Result<String, String> {
        let mut lines = Lines::default();
        let complete = self.each_file(arguments, |path| {
            let size = path.metadata().map_or(0, |m| m.len());
            lines.add(format!("{} ({size} bytes)", self.shown(path)))
        })?;
        Ok(lines.finish("There are no such files.", complete))
    }

    fn search(&self, arguments: &Value) -> Result<String, String> {
        let wanted = argument(arguments, "text")?.to_lowercase();
        if wanted.trim().is_empty() {
            return Err("text is empty. Use list_files to see which files there are.".into());
        }
        let mut lines = Lines::default();
        let complete = self.each_file(arguments, |path| {
            let Some(text) = text_of(path) else {
                return true;
            };
            let shown = self.shown(path);
            text.lines().enumerate().all(|(i, line)| {
                if !line.to_lowercase().contains(&wanted) {
                    return true;
                }
                let line = line.trim();
                let cut: String = line.chars().take(MAX_LINE_CHARS).collect();
                let more = if cut.len() < line.len() { "…" } else { "" };
                lines.add(format!("{shown}:{}: {cut}{more}", i + 1))
            })
        })?;
        Ok(lines.finish("Nothing was found.", complete))
    }

    /// Calls `with` for each file the arguments `folder` and `name` choose,
    /// by name, until it answers false. Links are not followed. Whether that
    /// was all of them.
    fn each_file(
        &self,
        arguments: &Value,
        mut with: impl FnMut(&Path) -> bool,
    ) -> Result<bool, String> {
        let start = match arguments["folder"].as_str().unwrap_or("") {
            "" | "." | "./" => self.home.to_path_buf(),
            folder => self.readable(folder)?,
        };
        let name = arguments["name"].as_str().filter(|n| !n.is_empty());
        if start.is_file() {
            return Ok(with(&start));
        }
        if !start.is_dir() {
            return Err("There is no such folder.".into());
        }
        let mut walked = 0;
        // The last is next, so each folder's entries are added backwards.
        let mut left = vec![start.clone()];
        while let Some(path) = left.pop() {
            walked += 1;
            if walked > MAX_WALKED {
                return Ok(false);
            }
            // Of a link this is the link itself, which is neither.
            let Ok(meta) = path.symlink_metadata() else {
                continue;
            };
            if meta.is_dir() {
                let entries = std::fs::read_dir(&path).into_iter().flatten().flatten();
                let mut entries: Vec<PathBuf> = entries.map(|e| e.path()).collect();
                entries.sort_unstable_by(|a, b| b.cmp(a));
                left.extend(entries);
            } else if meta.is_file() {
                let below = path.strip_prefix(&start).unwrap_or(&path);
                let below = below.to_string_lossy().replace('\\', "/");
                if name.is_none_or(|n| matches(n, &below)) && !with(&path) {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

/// A file's text; `None` when it has none, or is too large.
fn text_of(path: &Path) -> Option<String> {
    let small = path.metadata().is_ok_and(|m| m.len() <= MAX_TEXT_BYTES);
    let text = String::from_utf8(small.then(|| std::fs::read(path).ok())??).ok()?;
    (!text.contains('\0')).then_some(text)
}

/// An answer that grows by lines until it is full.
#[derive(Default)]
struct Lines {
    text: String,
    count: usize,
    chars: usize,
}

impl Lines {
    /// Whether there was room.
    fn add(&mut self, line: String) -> bool {
        let chars = line.chars().count() + 1;
        if self.count >= MAX_LINES || self.chars + chars > MAX_CHARS {
            return false;
        }
        self.text.push_str(&line);
        self.text.push('\n');
        self.count += 1;
        self.chars += chars;
        true
    }

    fn finish(mut self, none: &str, complete: bool) -> String {
        if self.count == 0 && complete {
            return none.to_string();
        }
        if !complete {
            self.text
                .push_str("[There is more. Narrow it down with folder or name.]");
        }
        self.text.trim_end().to_string()
    }
}

/// Whether a file fits `pattern`: `?` is one character and `*` any number of
/// them within a name, `**` also across folders. Without a `/` only the
/// file's own name counts. Upper and lower case are the same.
fn matches(pattern: &str, path: &str) -> bool {
    let pattern = pattern.replace('\\', "/").to_lowercase();
    let pattern = pattern.strip_prefix("./").unwrap_or(&pattern);
    let path = path.to_lowercase();
    let path = if pattern.contains('/') {
        path.as_str()
    } else {
        path.rsplit('/').next().unwrap_or("")
    };
    let path: Vec<char> = path.chars().collect();
    // Which starts of the path the pattern so far can stand for.
    let mut fits = vec![false; path.len() + 1];
    fits[0] = true;
    let mut rest = pattern;
    while let Some(c) = rest.chars().next() {
        let mut next = vec![false; path.len() + 1];
        if c == '*' {
            let across = rest.starts_with("**");
            // `**/` can also be no folder at all.
            let folders = rest.starts_with("**/");
            rest = rest.trim_start_matches('*');
            if folders {
                rest = &rest[1..];
            }
            let mut open = false;
            for i in 0..=path.len() {
                open |= fits[i];
                next[i] = if folders {
                    fits[i] || (open && i > 0 && path[i - 1] == '/')
                } else {
                    open
                };
                if !across && path.get(i) == Some(&'/') {
                    open = false;
                }
            }
        } else {
            rest = &rest[c.len_utf8()..];
            for (i, at) in path.iter().enumerate() {
                next[i + 1] = fits[i] && (*at == c || (c == '?' && *at != '/'));
            }
        }
        fits = next;
    }
    fits[path.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bot's folder beside its attachments and something of another's.
    struct World {
        root: tempfile::TempDir,
    }

    impl World {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            for dir in ["bot-1", "files", "bot-10"] {
                std::fs::create_dir(root.path().join(dir)).unwrap();
                std::fs::write(root.path().join(dir).join("a.txt"), format!("in {dir}")).unwrap();
            }
            Self { root }
        }

        fn at(&self, path: &str) -> PathBuf {
            path.split('/')
                .fold(self.root.path().to_path_buf(), |p, part| p.join(part))
        }

        /// Whether it worked, and what it said.
        fn call(&self, tool: &str, arguments: Value) -> (bool, String) {
            let files = self.at("files");
            let answer = call(tool, &arguments, &self.at("bot-1"), Some(&files));
            let text = answer["contentItems"][0]["text"].as_str().unwrap();
            (answer["success"] == true, text.to_string())
        }
    }

    #[test]
    fn no_tool_reaches_outside_the_folder() {
        let w = World::new();
        let outside = [
            w.at("bot-10/a.txt").display().to_string(),
            w.at("bot-10").display().to_string(),
            w.at("new.txt").display().to_string(),
            w.root.path().display().to_string(),
            "../bot-10/a.txt".into(),
            "..".into(),
            "sub/../../bot-10/a.txt".into(),
            "~/.ssh/id_rsa".into(),
            "/etc/passwd".into(),
            "C:/Windows/win.ini".into(),
            "C:a.txt".into(),
            r"\\server\share\a.txt".into(),
            " ".into(),
        ];
        for path in outside {
            for (tool, arguments) in [
                (READ, json!({ "path": path })),
                (WRITE, json!({ "path": path, "content": "x" })),
                (
                    EDIT,
                    json!({ "path": path, "old_text": "in", "new_text": "out" }),
                ),
                (LIST, json!({ "folder": path })),
                (SEARCH, json!({ "text": "in", "folder": path })),
            ] {
                // Elsewhere than on Windows these are odd names in the folder.
                if cfg!(not(windows)) && path.contains([':', '\\']) {
                    continue;
                }
                let (worked, said) = w.call(tool, arguments);
                assert!(!worked && said == REFUSED, "{tool} {path}: {said}");
            }
        }
        assert_eq!(
            std::fs::read_to_string(w.at("bot-10/a.txt")).unwrap(),
            "in bot-10"
        );
        assert!(!w.at("new.txt").exists());
    }

    #[test]
    fn attached_files_are_only_read() {
        let w = World::new();
        let path = w.at("files/a.txt").display().to_string();
        assert_eq!(
            w.call(READ, json!({ "path": path })),
            (true, "in files".into())
        );
        assert!(!w.call(WRITE, json!({ "path": path, "content": "x" })).0);
        let edit = json!({ "path": path, "old_text": "in", "new_text": "x" });
        assert!(!w.call(EDIT, edit).0);
        let found = w.call(SEARCH, json!({ "text": "FILES", "folder": path })).1;
        assert!(found.ends_with("a.txt:1: in files"), "{found}");
    }

    #[test]
    fn links_out_of_the_folder_lead_nowhere() {
        let w = World::new();
        let (target, link) = (w.at("bot-10"), w.at("bot-1/out"));
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).unwrap();
        // A junction, as links need a privilege there.
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .args([&link, &target])
                .output()
                .unwrap()
                .status
                .success()
        );
        assert!(link.join("a.txt").exists());
        assert!(!w.call(READ, json!({ "path": "out/a.txt" })).0);
        assert!(
            !w.call(WRITE, json!({ "path": "out/b.txt", "content": "x" }))
                .0
        );
        assert!(!w.call(LIST, json!({ "folder": "out" })).0);
        assert_eq!(w.call(LIST, json!({})).1, "a.txt (8 bytes)");
        assert_eq!(
            w.call(SEARCH, json!({ "text": "in" })).1,
            "a.txt:1: in bot-1"
        );
        assert!(!w.at("bot-10/b.txt").exists());
    }

    #[test]
    fn files_are_written_edited_and_found() {
        let w = World::new();
        let write =
            |path: &str, content: &str| w.call(WRITE, json!({ "path": path, "content": content }));
        let edit = |path: &str, old: &str, new: &str, all: bool| {
            let all = json!({ "path": path, "old_text": old, "new_text": new, "replace_all": all });
            w.call(EDIT, all)
        };
        let read = |path: &str| w.call(READ, json!({ "path": path })).1;

        assert_eq!(
            write("notes/dec/b.md", "one\ntwo two"),
            (true, "Wrote notes/dec/b.md.".into())
        );
        assert_eq!(write("a.txt", "new").1, "Replaced a.txt.");
        assert!(!write("notes", "x").0);

        assert_eq!(
            edit("notes/dec/b.md", "one", "1", false).1,
            "Changed notes/dec/b.md in 1 place."
        );
        let (worked, said) = edit("notes/dec/b.md", "two", "2", false);
        assert!(!worked && said.contains("2 times"), "{said}");
        assert_eq!(
            edit("notes/dec/b.md", "two", "2", true).1,
            "Changed notes/dec/b.md in 2 places."
        );
        assert_eq!(read("notes/dec/b.md"), "1\n2 2");
        assert!(!edit("notes/dec/b.md", "gone", "x", false).0);
        assert!(!edit("missing.md", "a", "b", false).0);
        write("win.txt", "a\r\nb\r\nc");
        assert!(edit("win.txt", "a\nb", "x\ny", false).0);
        assert_eq!(
            std::fs::read(w.at("bot-1/win.txt")).unwrap(),
            b"x\r\ny\r\nc"
        );

        assert_eq!(
            w.call(LIST, json!({})).1,
            "a.txt (3 bytes)\nnotes/dec/b.md (5 bytes)\nwin.txt (7 bytes)"
        );
        assert_eq!(
            w.call(LIST, json!({ "name": "*.md" })).1,
            "notes/dec/b.md (5 bytes)"
        );
        assert_eq!(
            w.call(LIST, json!({ "folder": "notes" })).1,
            "notes/dec/b.md (5 bytes)"
        );
        assert_eq!(
            w.call(LIST, json!({ "name": "*.pdf" })).1,
            "There are no such files."
        );
        assert_eq!(
            w.call(SEARCH, json!({ "text": "2 2" })).1,
            "notes/dec/b.md:2: 2 2"
        );
        assert_eq!(
            w.call(SEARCH, json!({ "text": "zebra" })).1,
            "Nothing was found."
        );
    }

    #[test]
    fn a_long_answer_says_there_is_more() {
        let w = World::new();
        let content = "needle\n".repeat(MAX_LINES + 1);
        w.call(WRITE, json!({ "path": "long.txt", "content": content }));
        let found = w.call(SEARCH, json!({ "text": "needle" })).1;
        assert_eq!(found.lines().count(), MAX_LINES + 1);
        assert!(found.ends_with("name.]"));
    }

    #[test]
    fn names_match_patterns() {
        for (pattern, path, fits) in [
            ("*.md", "a/b/Note.MD", true),
            ("*.md", "note.mdx", false),
            ("n?te*", "x/note.txt", true),
            ("a/*.md", "a/b.md", true),
            ("a/*.md", "a/b/c.md", false),
            ("a/**", "a/b/c.md", true),
            ("**/c.md", "a/b/c.md", true),
            ("**/c.md", "c.md", true),
            ("**/c.md", "abc.md", false),
            ("a/**/c.md", "a/c.md", true),
            ("./a/*", "a/b", true),
            ("", "a", false),
        ] {
            assert_eq!(matches(pattern, path), fits, "{pattern} {path}");
        }
    }
}
