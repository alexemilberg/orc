//! Finds the editors, file manager and terminals installed on this computer (`main/open-in.ts`): PATH first, then
//! each system's usual install folders.

use std::cmp::Ordering;

use super::{OpenTarget, TargetKind};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Os {
    Windows,
    Mac,
    Linux,
}

pub const THIS_OS: Os = if cfg!(windows) {
    Os::Windows
} else if cfg!(target_os = "macos") {
    Os::Mac
} else {
    Os::Linux
};

/// Stands for the folder in a launch's arguments.
pub const DIR: &str = "{dir}";

/// What the search looks at; tests have a disk of their own.
pub trait Disk {
    fn is_executable(&self, path: &str) -> bool;
    fn is_dir(&self, path: &str) -> bool;
    fn list(&self, dir: &str) -> Vec<String>;
    /// The start of a file.
    fn head(&self, path: &str) -> String;
}

pub struct RealDisk;

impl Disk for RealDisk {
    fn is_executable(&self, path: &str) -> bool {
        match std::fs::metadata(path) {
            #[cfg(unix)]
            Ok(m) => m.is_file() && std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0,
            #[cfg(not(unix))]
            Ok(m) => m.is_file(),
            // Windows' app aliases (WindowsApps\wt.exe) cannot be followed, though they run.
            Err(_) => cfg!(windows) && std::fs::symlink_metadata(path).is_ok_and(|m| !m.is_dir()),
        }
    }

    fn is_dir(&self, path: &str) -> bool {
        std::path::Path::new(path).is_dir()
    }

    fn list(&self, dir: &str) -> Vec<String> {
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()
    }

    fn head(&self, path: &str) -> String {
        use std::io::Read;
        let mut head = vec![];
        if let Ok(file) = std::fs::File::open(path) {
            file.take(4096).read_to_end(&mut head).ok();
        }
        String::from_utf8_lossy(&head).into_owned()
    }
}

/// How a target starts; `DIR` in an argument is the folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub command: String,
    pub args: Vec<String>,
    /// A terminal only: its arguments before a command to run in the folder.
    pub run: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub target: OpenTarget,
    /// None for the file manager, and for an editor that runs in a terminal.
    pub launch: Option<Launch>,
    /// A terminal editor's program, run inside the chosen terminal.
    pub terminal_editor: Option<String>,
    pub icon: Option<String>,
}

#[derive(Clone, Copy)]
enum Root {
    /// `%LOCALAPPDATA%\Programs`
    Local,
    ProgramFiles,
    ProgramFilesX86,
}

/// Windows folders: a root, then names. One ending in `*` matches by prefix, the newest version first.
type WinDir = (Root, Vec<String>);

struct Editor {
    id: &'static str,
    name: &'static str,
    /// Programs looked up on PATH, in order.
    commands: Vec<String>,
    mac_apps: Vec<&'static str>,
    win_dirs: Vec<WinDir>,
    /// The app's own program, looked for beside the command and up to three folders above. It is started instead
    /// of a `.cmd` shim (no console, no cmd.exe reading the path) and gives the icon.
    win_exe: &'static str,
}

fn names(all: &[&str]) -> Vec<String> {
    all.iter().map(|s| (*s).to_owned()).collect()
}

fn electron(id: &'static str, name: &'static str, command: &str, folder: &str, exe: &'static str, app: &'static str) -> Editor {
    let win_dirs = vec![
        (Root::Local, names(&[folder, "bin"])),
        (Root::Local, names(&[folder, "resources", "app", "bin"])),
        (Root::ProgramFiles, names(&[folder, "bin"])),
    ];
    Editor { id, name, commands: names(&[command]), mac_apps: vec![app], win_dirs, win_exe: exe }
}

fn jetbrains(id: &'static str, name: &'static str, exe: &'static str, folder: &str, mac_apps: &[&'static str]) -> Editor {
    let long = exe.trim_end_matches(".exe");
    let versions = format!("{folder}*");
    let win_dirs = vec![(Root::ProgramFiles, names(&["JetBrains", &versions, "bin"])), (Root::Local, names(&[&versions, "bin"]))];
    let mac_apps = if mac_apps.is_empty() { vec![name] } else { mac_apps.to_vec() };
    Editor { id, name, commands: names(&[long, long.trim_end_matches("64")]), mac_apps, win_dirs, win_exe: exe }
}

/// In menu order.
fn editors() -> Vec<Editor> {
    vec![
        electron("vscode", "VS Code", "code", "Microsoft VS Code", "Code.exe", "Visual Studio Code"),
        electron("cursor", "Cursor", "cursor", "cursor", "Cursor.exe", "Cursor"),
        electron("windsurf", "Windsurf", "windsurf", "Windsurf", "Windsurf.exe", "Windsurf"),
        Editor { id: "zed", name: "Zed", commands: names(&["zed"]), mac_apps: vec!["Zed"], win_dirs: vec![(Root::Local, names(&["Zed", "bin"]))], win_exe: "Zed.exe" },
        electron("vscode-insiders", "VS Code Insiders", "code-insiders", "Microsoft VS Code Insiders", "Code - Insiders.exe", "Visual Studio Code - Insiders"),
        electron("vscodium", "VSCodium", "codium", "VSCodium", "VSCodium.exe", "VSCodium"),
        electron("trae", "Trae", "trae", "Trae", "Trae.exe", "Trae"),
        electron("kiro", "Kiro", "kiro", "Kiro", "Kiro.exe", "Kiro"),
        electron("positron", "Positron", "positron", "Positron", "Positron.exe", "Positron"),
        electron("antigravity", "Antigravity", "antigravity", "Antigravity", "Antigravity.exe", "Antigravity"),
        Editor {
            id: "sublime",
            name: "Sublime Text",
            commands: names(&["subl"]),
            mac_apps: vec!["Sublime Text"],
            win_dirs: vec![(Root::ProgramFiles, names(&["Sublime Text"])), (Root::ProgramFiles, names(&["Sublime Text 3"])), (Root::Local, names(&["Sublime Text"]))],
            win_exe: "sublime_text.exe",
        },
        jetbrains("intellij", "IntelliJ IDEA", "idea64.exe", "IntelliJ IDEA", &["IntelliJ IDEA", "IntelliJ IDEA Ultimate", "IntelliJ IDEA CE"]),
        jetbrains("webstorm", "WebStorm", "webstorm64.exe", "WebStorm", &[]),
        jetbrains("pycharm", "PyCharm", "pycharm64.exe", "PyCharm", &["PyCharm", "PyCharm Professional Edition", "PyCharm CE"]),
        jetbrains("goland", "GoLand", "goland64.exe", "GoLand", &[]),
        jetbrains("rustrover", "RustRover", "rustrover64.exe", "RustRover", &[]),
        jetbrains("clion", "CLion", "clion64.exe", "CLion", &[]),
        jetbrains("rider", "Rider", "rider64.exe", "JetBrains Rider", &[]),
        jetbrains("phpstorm", "PhpStorm", "phpstorm64.exe", "PhpStorm", &[]),
        jetbrains("rubymine", "RubyMine", "rubymine64.exe", "RubyMine", &[]),
        Editor {
            id: "android-studio",
            name: "Android Studio",
            commands: names(&["studio64", "studio"]),
            mac_apps: vec!["Android Studio"],
            win_dirs: vec![(Root::ProgramFiles, names(&["Android", "Android Studio", "bin"]))],
            win_exe: "studio64.exe",
        },
        Editor {
            id: "visual-studio",
            name: "Visual Studio",
            commands: names(&["devenv"]),
            mac_apps: vec![],
            win_dirs: [Root::ProgramFiles, Root::ProgramFilesX86].map(|r| (r, names(&["Microsoft Visual Studio", "*", "*", "Common7", "IDE"]))).into(),
            win_exe: "devenv.exe",
        },
    ]
}

/// Editors that run inside a terminal.
const TERMINAL_EDITORS: [(&str, &str, &[&str]); 3] = [("neovim", "Neovim", &["nvim"]), ("vim", "Vim", &["vim"]), ("helix", "Helix", &["hx", "helix"])];

/// On Linux: a terminal, how it opens in a folder, and what goes before a command to run there.
type LinuxTerminal = (&'static str, &'static str, &'static str, &'static [&'static str], &'static [&'static str]);
const LINUX_TERMINALS: [LinuxTerminal; 8] = [
    ("gnome-terminal", "GNOME Terminal", "gnome-terminal", &["--working-directory={dir}"], &["--"]),
    ("konsole", "Konsole", "konsole", &["--workdir", DIR], &["-e"]),
    ("xfce4-terminal", "Xfce Terminal", "xfce4-terminal", &["--working-directory={dir}"], &["-x"]),
    ("ghostty", "Ghostty", "ghostty", &["--working-directory={dir}"], &["-e"]),
    ("kitty", "kitty", "kitty", &["--directory", DIR], &[]),
    ("alacritty", "Alacritty", "alacritty", &["--working-directory", DIR], &["-e"]),
    ("wezterm", "WezTerm", "wezterm", &["start", "--cwd", DIR], &["--"]),
    ("foot", "foot", "foot", &["--working-directory={dir}"], &[]),
];

pub struct Finder<'a> {
    pub os: Os,
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub home: String,
    pub disk: &'a dyn Disk,
}

fn target(id: &str, name: &str, kind: TargetKind) -> OpenTarget {
    OpenTarget { id: id.into(), name: name.into(), kind, in_terminal: false, runs_editors: false }
}

impl Finder<'_> {
    /// Every installed app: editors, the file manager, then terminals.
    pub fn find(&self) -> Vec<Entry> {
        let terminals = self.terminals();
        let mut all: Vec<Entry> = editors().iter().filter_map(|e| self.editor(e)).collect();
        // Shown only when a terminal can run them.
        if terminals.iter().any(|t| t.target.runs_editors) {
            for (id, name, commands) in TERMINAL_EDITORS {
                if let Some(cli) = commands.iter().find_map(|c| self.on_path(c)) {
                    let target = OpenTarget { in_terminal: true, ..target(id, name, TargetKind::Editor) };
                    all.push(Entry { target, launch: None, icon: Some(cli.clone()), terminal_editor: Some(cli) });
                }
            }
        }
        all.push(self.file_manager());
        all.extend(terminals);
        all
    }

    fn join(&self, dir: &str, name: &str) -> String {
        let sep = if self.os == Os::Windows { '\\' } else { '/' };
        format!("{}{sep}{name}", dir.trim_end_matches(sep))
    }

    fn var(&self, name: &str) -> Option<String> {
        (self.env)(name).filter(|v| !v.is_empty())
    }

    fn path_dirs(&self) -> Vec<String> {
        let sep = if self.os == Os::Windows { ';' } else { ':' };
        let mut dirs: Vec<String> = self.var("PATH").unwrap_or_default().split(sep).filter(|d| !d.is_empty()).map(str::to_owned).collect();
        // An app started from the desktop may not get the shell's PATH.
        dirs.extend(names(match self.os {
            Os::Windows => &[],
            Os::Mac => &["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"],
            Os::Linux => &["/usr/local/bin", "/usr/bin"],
        }));
        dirs
    }

    /// Windows runs only these; a bare file beside a `.cmd` is a shell script for Git Bash or WSL.
    fn file_names(&self, command: &str) -> Vec<String> {
        if self.os != Os::Windows {
            return vec![command.to_owned()];
        }
        let extensions = self.var("PATHEXT").unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into()).to_lowercase();
        extensions.split(';').filter(|e| matches!(*e, ".com" | ".exe" | ".bat" | ".cmd")).map(|e| format!("{command}{e}")).collect()
    }

    fn find_in(&self, command: &str, dirs: &[String], skip: impl Fn(&str) -> bool) -> Option<String> {
        let files = self.file_names(command);
        dirs.iter().flat_map(|d| files.iter().map(move |f| self.join(d, f))).find(|p| self.disk.is_executable(p) && !skip(p))
    }

    fn on_path(&self, command: &str) -> Option<String> {
        self.find_in(command, &self.path_dirs(), |_| false)
    }

    fn expand(&self, dirs: &[WinDir]) -> Vec<String> {
        let mut out = vec![];
        for (root, segments) in dirs {
            let root = match root {
                Root::Local => self.var("LOCALAPPDATA").map(|d| self.join(&d, "Programs")),
                Root::ProgramFiles => self.var("ProgramFiles"),
                Root::ProgramFilesX86 => self.var("ProgramFiles(x86)"),
            };
            let mut found: Vec<String> = root.into_iter().collect();
            for s in segments {
                found = match s.strip_suffix('*') {
                    None => found.iter().map(|d| self.join(d, s)).collect(),
                    Some(prefix) => found.iter().flat_map(|d| self.newest_first(d, &prefix.to_lowercase())).collect(),
                };
            }
            out.extend(found);
        }
        out
    }

    fn newest_first(&self, dir: &str, prefix: &str) -> Vec<String> {
        let mut found: Vec<String> = self.disk.list(dir).into_iter().filter(|n| n.to_lowercase().starts_with(prefix)).collect();
        found.sort_by(|a, b| by_number(b, a));
        found.iter().map(|n| self.join(dir, n)).filter(|p| self.disk.is_dir(p)).collect()
    }

    /// The app's own program beside a command or up to three folders above it.
    fn own_exe(&self, cli: &str, exe: &str) -> Option<String> {
        let mut dir = cli;
        for _ in 0..4 {
            dir = dir.rsplit_once('\\')?.0;
            let path = self.join(dir, exe);
            if self.disk.is_executable(&path) {
                return Some(path);
            }
        }
        None
    }

    fn mac_bundle(&self, apps: &[&str]) -> Option<String> {
        let roots = ["/Applications".to_owned(), self.join(&self.home, "Applications")];
        apps.iter().flat_map(|a| roots.iter().map(move |r| format!("{r}/{a}.app"))).find(|p| self.disk.is_dir(p))
    }

    fn editor(&self, e: &Editor) -> Option<Entry> {
        if e.id == "visual-studio" && self.os != Os::Windows {
            return None;
        }
        // Cursor's agent installs a `cursor` that only runs `cursor agent`.
        let skip = |p: &str| e.id == "cursor" && self.disk.head(p).contains("No Cursor IDE installation found");
        let dirs = self.path_dirs();
        let installed = || {
            let dirs = if self.os == Os::Windows { self.expand(&e.win_dirs) } else { vec![] };
            e.commands.iter().find_map(|c| self.find_in(c, &dirs, |_| false))
        };
        let cli = e.commands.iter().find_map(|c| self.find_in(c, &dirs, skip)).or_else(installed);
        let bundle = if self.os == Os::Mac { self.mac_bundle(&e.mac_apps) } else { None };
        let (command, args, icon) = match (cli, bundle) {
            (Some(cli), _) if self.os == Os::Windows => {
                let exe = self.own_exe(&cli, e.win_exe).unwrap_or(cli);
                (exe.clone(), names(&[DIR]), exe)
            }
            (Some(cli), bundle) => (cli.clone(), names(&[DIR]), bundle.unwrap_or(cli)),
            (None, Some(app)) => ("/usr/bin/open".into(), names(&["-a", &app, DIR]), app),
            (None, None) => return None,
        };
        Some(Entry { target: target(e.id, e.name, TargetKind::Editor), launch: Some(Launch { command, args, run: None }), terminal_editor: None, icon: Some(icon) })
    }

    fn file_manager(&self) -> Entry {
        let (name, icon) = match self.os {
            Os::Mac => ("Finder", Some("/System/Library/CoreServices/Finder.app".into())),
            Os::Windows => ("File Explorer", Some(self.join(&self.var("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()), "explorer.exe"))),
            Os::Linux => ("File Manager", None),
        };
        Entry { target: target("file-manager", name, TargetKind::FileManager), launch: None, terminal_editor: None, icon }
    }

    fn terminals(&self) -> Vec<Entry> {
        let terminal = |id: &str, name: &str, launch: Launch, icon: Option<String>| Entry {
            target: OpenTarget { runs_editors: launch.run.is_some(), ..target(id, name, TargetKind::Terminal) },
            launch: Some(launch),
            terminal_editor: None,
            icon,
        };
        match self.os {
            Os::Windows => {
                let alias = || self.var("LOCALAPPDATA").map(|d| self.join(&d, "Microsoft\\WindowsApps\\wt.exe")).filter(|p| self.disk.is_executable(p));
                if let Some(wt) = self.on_path("wt").or_else(alias) {
                    let args = names(&["-d", DIR]);
                    return vec![terminal("windows-terminal", "Windows Terminal", Launch { command: wt.clone(), args: args.clone(), run: Some(args) }, Some(wt))];
                }
                // `start` gives the prompt a console of its own. It starts in the launch's folder, so the path
                // never passes through cmd.exe.
                let cmd = self.var("ComSpec").unwrap_or_else(|| "cmd.exe".into());
                let args = names(&["/d", "/s", "/v:off", "/c", &format!("\"start \"\" \"{cmd}\"\"")]);
                vec![terminal("command-prompt", "Command Prompt", Launch { command: cmd.clone(), args, run: None }, Some(cmd))]
            }
            Os::Mac => {
                let system = Some("/System/Applications/Utilities/Terminal.app".to_owned()).filter(|p| self.disk.is_dir(p));
                let apps = [
                    ("terminal", "Terminal", system),
                    ("iterm2", "iTerm2", self.mac_bundle(&["iTerm"])),
                    ("ghostty", "Ghostty", self.mac_bundle(&["Ghostty"])),
                    ("warp", "Warp", self.mac_bundle(&["Warp"])),
                ];
                let entry = |(id, name, app): (&str, &str, Option<String>)| {
                    let app = app?;
                    // Only Ghostty takes a command through `open`; the others need AppleScript.
                    let run = (id == "ghostty").then(|| names(&["-na", &app, "--args", "--working-directory={dir}", "-e"]));
                    Some(terminal(id, name, Launch { command: "/usr/bin/open".into(), args: names(&["-a", &app, DIR]), run }, Some(app)))
                };
                apps.into_iter().filter_map(entry).collect()
            }
            Os::Linux => {
                let entry = |(id, name, command, args, exec): (&str, &str, &str, &[&str], &[&str])| {
                    let run = names(&[args, exec].concat());
                    Some(terminal(id, name, Launch { command: self.on_path(command)?, args: names(args), run: Some(run) }, None))
                };
                let mut found: Vec<Entry> = LINUX_TERMINALS.into_iter().filter_map(entry).collect();
                if found.is_empty()
                    && let Some(command) = self.on_path("x-terminal-emulator")
                {
                    found.push(terminal("terminal", "Terminal", Launch { command, args: vec![], run: Some(names(&["-e"])) }, None));
                }
                found
            }
        }
    }
}

/// Orders names so that `2024.10` comes after `2024.9`.
fn by_number(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    let digits = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
    loop {
        let (Some(x), Some(y)) = (a.first(), b.first()) else { return a.len().cmp(&b.len()) };
        let (n, m) = (digits(a), digits(b));
        let order = if n > 0 && m > 0 {
            let value = |s: &[u8]| std::str::from_utf8(s).ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(u64::MAX);
            let order = value(&a[..n]).cmp(&value(&b[..m]));
            (a, b) = (&a[n..], &b[m..]);
            order
        } else {
            (a, b) = (&a[1..], &b[1..]);
            x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase())
        };
        if order.is_ne() {
            return order;
        }
    }
}
