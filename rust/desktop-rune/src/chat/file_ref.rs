//! Files that replies name: links to them, and paths in inline code (`lib/file-ref.ts`).

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRef {
    /// Relative to the worktree, or absolute.
    pub path: String,
    /// 1-based.
    pub line: Option<u32>,
}

/// Extensions inline code may have, in lower case: the languages the app highlights, and plain text.
const KNOWN: &[&str] = &[
    "astro", "atom", "bash", "bashrc", "bat", "c", "c++", "cc", "cfg", "cjs", "cmake", "conf", "cpp", "cs", "csproj", "css", "csv", "cts",
    "cxx", "dart", "diff", "editorconfig", "env", "ex", "exs", "gemspec", "gitattributes", "gitignore", "go", "gql", "gradle", "graphql",
    "gyp", "h", "h++", "hcl", "hh", "hpp", "htm", "html", "hxx", "ini", "java", "js", "json", "json5", "jsonc", "jsp", "jsx", "kt", "kts",
    "less", "lock", "log", "lua", "m", "mak", "make", "markdown", "md", "mjs", "mk", "mkd", "mkdown", "mm", "mod", "mts", "patch", "php",
    "pl", "plist", "pm", "podspec", "prisma", "properties", "props", "proto", "ps1", "psd1", "psm1", "py", "pyi", "r", "rb", "rs", "rss",
    "scss", "sh", "sln", "sql", "sum", "svelte", "svg", "swift", "targets", "tf", "thor", "toml", "ts", "tsv", "tsx", "txt", "vb", "vue",
    "wasm", "webmanifest", "wsf", "xhtml", "xjb", "xml", "xsd", "xsl", "yaml", "yml", "zig", "zsh", "zshrc",
];
/// Files known by their whole name.
const NAMES: &[&str] = &["containerfile", "dockerfile", "gemfile", "gnumakefile", "makefile", "rakefile"];
const HOST_ENDS: &[&str] = &["ai", "app", "co", "com", "dev", "gg", "io", "net", "org", "sh"];

fn is_slash(c: char) -> bool {
    c == '/' || c == '\\'
}

fn has_drive(path: &str) -> bool {
    let mut c = path.chars();
    c.next().is_some_and(|c| c.is_ascii_alphabetic()) && c.next() == Some(':') && c.next().is_some_and(is_slash)
}

fn double_slash(path: &str) -> bool {
    path.chars().take(2).filter(|c| is_slash(*c)).count() == 2
}

/// The digits at the start of `s`, and what follows them.
fn digits(s: &str) -> Option<(&str, &str)> {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    (end > 0).then(|| s.split_at(end))
}

/// `12`, `12:5`, `12-20` or `12:5-20`: what follows a colon.
fn colon_line(s: &str) -> Option<&str> {
    let (line, mut rest) = digits(s)?;
    for mark in [':', '-'] {
        if let Some(after) = rest.strip_prefix(mark) {
            rest = digits(after)?.1;
        }
    }
    rest.is_empty().then_some(line)
}

/// `12`, `12C5`, `12-L20` or `12C1-L20C5`: what follows `#L`.
fn hash_line(s: &str) -> Option<&str> {
    fn column(rest: &str) -> Option<&str> {
        rest.strip_prefix('C').map_or(Some(rest), |r| digits(r).map(|d| d.1))
    }
    let (line, rest) = digits(s)?;
    let mut rest = column(rest)?;
    if let Some(to) = rest.strip_prefix('-') {
        rest = column(digits(to.strip_prefix('L').unwrap_or(to))?.1)?;
    }
    rest.is_empty().then_some(line)
}

/// Takes the line off the end of a path.
fn split(text: &str) -> (&str, Option<u32>) {
    let at = text
        .char_indices()
        .find_map(|(i, c)| match c {
            ':' => colon_line(&text[i + 1..]).map(|l| (i, l)),
            '#' => hash_line(text[i + 1..].strip_prefix('L')?).map(|l| (i, l)),
            _ => None,
        });
    match at {
        Some((i, line)) => (&text[..i], line.parse().ok().filter(|n| *n > 0)),
        None => (text, None),
    }
}

/// Percent-decoded, or as it was when that is not valid.
pub fn decode(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let Some(byte) = text.get(i + 1..i + 3).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|h| u8::from_str_radix(h, 16).ok()) else {
                return text.to_owned();
            };
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// Files that go by a bare name, for `Makefile:3`.
fn is_bare_name(path: &str) -> bool {
    let name = path.to_ascii_lowercase();
    matches!(name.as_str(), "license" | "readme" | "changelog" | "copying" | "authors" | "codeowners")
        || name.ends_with("file") && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The file a markdown link leads to; None for a web address, an anchor or anything else.
pub fn link_file_ref(href: &str) -> Option<FileRef> {
    if href.is_empty() || href.starts_with(['#', '?']) || href.starts_with("//") || href.starts_with("\\\\") {
        return None;
    }
    let mut target = href;
    if href.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("file:")) {
        // `file:///C:/a` and `file:///a`; one with a host is another machine's.
        let rest = href[5..].strip_prefix("//")?;
        let rest = if rest.get(..9).is_some_and(|s| s.eq_ignore_ascii_case("localhost")) { &rest[9..] } else { rest };
        target = rest.starts_with('/').then_some(rest)?;
    }
    let (raw, line) = split(target);
    // The rest of a query or an anchor is not part of the file's name.
    let path = decode(raw.split(['?', '#']).next().unwrap_or_default());
    let path = path.strip_prefix('/').filter(|p| has_drive(p)).map(str::to_owned).unwrap_or(path);
    if path.is_empty() || double_slash(&path) {
        return None;
    }
    // What still has a colon is another scheme (`mailto:`), unless it is a drive.
    if !has_drive(&path) && path.contains(':') {
        return None;
    }
    // `tel:123` and `localhost:3000` read like a name and a line: ask for a file's name. `#L3` is only ever a line.
    let hash = target.rfind('#').is_some_and(|i| target[i..].starts_with("#L"));
    if line.is_some() && !hash && !path.contains(['\\', '/', '.']) && !is_bare_name(&path) {
        return None;
    }
    Some(FileRef { path, line })
}

/// Starts at a web host: `github.com/me/repo.js`.
fn on_host(path: &str) -> bool {
    let Some(host) = path.split(is_slash).next().filter(|h| h.len() < path.len()) else { return false };
    let Some((names, end)) = host.rsplit_once('.') else { return false };
    HOST_ENDS.contains(&end.to_ascii_lowercase().as_str())
        && names.split('.').all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
}

fn is_known_file(path: &str) -> bool {
    let name = path.rsplit(is_slash).next().unwrap_or_default().to_ascii_lowercase();
    NAMES.contains(&name.as_str())
        || name.starts_with("dockerfile.")
        || name.rsplit_once('.').is_some_and(|(_, ext)| KNOWN.contains(&ext))
}

/// The file inline code names. Only a path with a folder and a known kind of file counts, so
/// `and/or`, `foo.bar` and `application/vnd.api` stay code.
pub fn code_file_ref(code: &str) -> Option<FileRef> {
    if code.contains(|c: char| c.is_whitespace() || "*<>|\"'`$(){}".contains(c)) || code.contains("://") {
        return None;
    }
    let (path, line) = split(code);
    let undriven = if has_drive(path) { &path[3..] } else { path };
    if double_slash(path) || undriven.contains(':') {
        return None;
    }
    // The home folder and web hosts are never in the worktree.
    if !path.contains(is_slash) || path.starts_with('~') || on_host(path) {
        return None;
    }
    is_known_file(path).then(|| FileRef { path: path.to_owned(), line })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_lead_to_files() {
        for (href, path, line) in [
            ("src/a.ts", "src/a.ts", None),
            ("./README.md", "./README.md", None),
            ("Makefile", "Makefile", None),
            ("a.ts:12", "a.ts", Some(12)),
            ("src/a.ts:12:5", "src/a.ts", Some(12)),
            ("src/a.ts:12-20", "src/a.ts", Some(12)),
            ("src/a.ts#L12", "src/a.ts", Some(12)),
            ("src/a.ts#L12-L20", "src/a.ts", Some(12)),
            ("Makefile#L12", "Makefile", Some(12)),
            ("Dockerfile:3", "Dockerfile", Some(3)),
            ("LICENSE:3", "LICENSE", Some(3)),
            ("docs/a.md#setup", "docs/a.md", None),
            ("my%20notes/a.md", "my notes/a.md", None),
            ("/home/me/a.ts:3", "/home/me/a.ts", Some(3)),
            ("C:/w/a.ts:3", "C:/w/a.ts", Some(3)),
            ("C:%5Cw%5Ca.ts", "C:\\w\\a.ts", None),
            ("/C:/w/a.ts", "C:/w/a.ts", None),
            ("file:///C:/w/a.ts#L4", "C:/w/a.ts", Some(4)),
            ("file:///home/a.ts", "/home/a.ts", None),
        ] {
            assert_eq!(link_file_ref(href), Some(FileRef { path: path.into(), line }), "{href}");
        }
        for href in [
            "", "#top", "https://x.dev/a.ts", "https://x.dev/a.ts:12", "//host/a.ts", "\\\\host\\a.ts", "%5C%5Chost/a.ts", "file://host/a.ts",
            "mailto:a@b.c", "javascript:alert(1)", "tel:123", "localhost:3000",
        ] {
            assert_eq!(link_file_ref(href), None, "{href}");
        }
    }

    #[test]
    fn code_names_a_file_only_with_a_folder_and_a_known_kind() {
        for (code, path, line) in [
            ("src/a.ts:12", "src/a.ts", Some(12)),
            ("docker/Dockerfile", "docker/Dockerfile", None),
            ("App.Tests/Foo.cs", "App.Tests/Foo.cs", None),
            ("rust/Cargo.lock", "rust/Cargo.lock", None),
            ("C:\\w\\a.ts", "C:\\w\\a.ts", None),
        ] {
            assert_eq!(code_file_ref(code), Some(FileRef { path: path.into(), line }), "{code}");
        }
        for code in [
            "foo.bar", "~/.orc", "~/.claude/settings.json", "github.com/user/repo.git", "github.com/user/a.js", "application/vnd.api", "and/or",
            "src/", "src/*.ts", "npm run a/b.js", "https://x.dev/a.ts", "release/1.2", "//host/a.ts", "src/a.ts\n",
        ] {
            assert_eq!(code_file_ref(code), None, "{code}");
        }
    }
}
