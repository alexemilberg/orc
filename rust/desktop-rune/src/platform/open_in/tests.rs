use super::apps::Disk;
use super::*;

/// A computer with these programs (and folders, ending in a separator).
struct Machine {
    os: Os,
    files: Vec<&'static str>,
    vars: Vec<(&'static str, &'static str)>,
    agent_shim: Option<&'static str>,
}

impl Disk for Machine {
    fn is_executable(&self, path: &str) -> bool {
        self.files.iter().any(|f| f.eq_ignore_ascii_case(path))
    }
    fn is_dir(&self, path: &str) -> bool {
        self.files.iter().any(|f| f.strip_prefix(path).is_some_and(|rest| rest.starts_with(['/', '\\'])))
    }
    fn list(&self, dir: &str) -> Vec<String> {
        let inside = |f: &&str| f.strip_prefix(dir)?.strip_prefix(['/', '\\'])?.split(['/', '\\']).next().map(str::to_owned);
        let mut all: Vec<String> = self.files.iter().filter_map(inside).collect();
        all.dedup();
        all
    }
    fn head(&self, path: &str) -> String {
        if self.agent_shim == Some(path) { "echo No Cursor IDE installation found".into() } else { String::new() }
    }
}

const CMD: &str = r"C:\Windows\System32\cmd.exe";

fn windows(files: &[&'static str]) -> Machine {
    let vars = vec![("PATH", r"C:\bin;C:\tools"), ("LOCALAPPDATA", r"C:\Local"), ("ProgramFiles", r"C:\PF"), ("ProgramFiles(x86)", r"C:\PF86"), ("SystemRoot", r"C:\Windows"), ("ComSpec", CMD)];
    Machine { os: Os::Windows, files: files.to_vec(), vars, agent_shim: None }
}

fn unix(os: Os, files: &[&'static str]) -> Machine {
    Machine { os, files: files.to_vec(), vars: vec![("PATH", "/bin")], agent_shim: None }
}

impl Machine {
    fn find(&self) -> Vec<Entry> {
        let env = |name: &str| self.vars.iter().find(|(k, _)| *k == name).map(|(_, v)| (*v).to_owned());
        Finder { os: self.os, env: &env, home: "/home/me".into(), disk: self }.find()
    }

    fn ids(&self) -> Vec<String> {
        self.find().into_iter().map(|e| e.target.id).collect()
    }

    /// The command line an app opens a folder with.
    fn line(&self, target: &str, terminal: Option<&str>, dir: &str) -> Result<String, String> {
        let spec = plan(&self.find(), target, terminal, dir, self.os, Some(CMD.into()))?;
        Ok(spec.map_or("shell".into(), |s| std::iter::once(s.command).chain(s.args).collect::<Vec<_>>().join(" ")))
    }
}

#[test]
fn starts_an_editors_own_program_rather_than_its_shim() {
    let m = windows(&[r"C:\bin\cursor.cmd", r"C:\Cursor.exe"]);
    assert_eq!(m.ids(), ["cursor", "file-manager", "command-prompt"]);
    assert_eq!(m.line("cursor", None, r"D:\a b").unwrap(), r"C:\Cursor.exe D:\a b");
    // Only the shim is left: cmd.exe runs it, and would expand some names.
    let m = windows(&[r"C:\bin\cursor.cmd"]);
    assert_eq!(m.line("cursor", None, r"D:\a b").unwrap(), format!(r#"{CMD} /d /s /v:off /c ""C:\bin\cursor.cmd" "D:\a b"""#));
    let refused = m.line("cursor", None, r"D:\%USERNAME%\tree").unwrap_err();
    assert_eq!(refused, "Could not open Cursor: this folder's name cannot be passed safely to its launcher.");
}

#[test]
fn a_file_without_extension_does_not_run_on_windows() {
    assert_eq!(windows(&[r"C:\bin\code"]).ids(), ["file-manager", "command-prompt"]);
}

#[test]
fn finds_editors_off_path_newest_version_first() {
    let m = windows(&[
        r"C:\Local\Programs\Microsoft VS Code\bin\code.cmd",
        r"C:\Local\Programs\Microsoft VS Code\Code.exe",
        r"C:\PF\JetBrains\IntelliJ IDEA 2024.9\bin\idea64.exe",
        r"C:\PF\JetBrains\IntelliJ IDEA 2024.10\bin\idea64.exe",
        r"C:\PF86\Microsoft Visual Studio\2022\Community\Common7\IDE\devenv.exe",
    ]);
    assert_eq!(m.ids()[..3], ["vscode", "intellij", "visual-studio"]);
    assert_eq!(m.line("vscode", None, "D:").unwrap(), r"C:\Local\Programs\Microsoft VS Code\Code.exe D:");
    assert_eq!(m.line("intellij", None, "D:").unwrap(), r"C:\PF\JetBrains\IntelliJ IDEA 2024.10\bin\idea64.exe D:");
}

#[test]
fn opens_windows_terminal_or_a_prompt_that_starts_there() {
    let m = windows(&[r"C:\Local\Microsoft\WindowsApps\wt.exe", r"C:\bin\nvim.exe"]);
    assert_eq!(m.line("windows-terminal", None, r"D:\t").unwrap(), r"C:\Local\Microsoft\WindowsApps\wt.exe -d D:\t");
    assert_eq!(m.line("neovim", None, r"D:\t").unwrap(), r"C:\Local\Microsoft\WindowsApps\wt.exe -d D:\t C:\bin\nvim.exe D:\t");
    assert_eq!(m.line("neovim", None, r"D:\a;b").unwrap_err(), "Could not open Neovim: this folder's name cannot be passed safely to the terminal.");
    // The path is not in the prompt's command, so any name works.
    assert_eq!(windows(&[]).line("command-prompt", None, r"D:\%TEMP%").unwrap(), format!(r#"{CMD} /d /s /v:off /c "start "" "{CMD}"""#));
}

#[test]
fn opens_a_mac_app_without_a_command_and_skips_cursors_agent() {
    let mut m = unix(Os::Mac, &["/Applications/Cursor.app/x", "/System/Applications/Utilities/Terminal.app/x", "/bin/cursor"]);
    m.agent_shim = Some("/bin/cursor");
    assert_eq!(m.ids(), ["cursor", "file-manager", "terminal"]);
    assert_eq!(m.line("cursor", None, "/tree").unwrap(), "/usr/bin/open -a /Applications/Cursor.app /tree");
    let m = unix(Os::Mac, &["/home/me/Applications/Ghostty.app/x", "/bin/nvim"]);
    assert_eq!(m.line("neovim", None, "/t").unwrap(), "/usr/bin/open -na /home/me/Applications/Ghostty.app --args --working-directory=/t -e /bin/nvim /t");
}

#[test]
fn runs_a_terminal_editor_in_the_chosen_terminal() {
    let m = unix(Os::Linux, &["/bin/nvim", "/bin/konsole", "/bin/kitty", "/bin/wezterm"]);
    assert_eq!(m.ids(), ["neovim", "file-manager", "konsole", "kitty", "wezterm"]);
    assert_eq!(m.line("neovim", None, "/t").unwrap(), "/bin/konsole --workdir /t -e /bin/nvim /t");
    assert_eq!(m.line("neovim", Some("kitty"), "/t").unwrap(), "/bin/kitty --directory /t /bin/nvim /t");
    assert_eq!(m.line("neovim", Some("gone"), "/t").unwrap(), "/bin/konsole --workdir /t -e /bin/nvim /t");
    assert_eq!(m.line("wezterm", None, "/t").unwrap(), "/bin/wezterm start --cwd /t");
    assert_eq!(m.line("file-manager", None, "/t").unwrap(), "shell");
    assert_eq!(m.line("vscode", None, "/t").unwrap_err(), "That app is not installed any more.");
}

#[test]
fn hides_terminal_editors_when_no_terminal_can_run_them() {
    assert_eq!(windows(&[r"C:\bin\nvim.exe"]).ids(), ["file-manager", "command-prompt"]);
}

#[test]
fn the_button_opens_the_remembered_app_while_it_is_installed() {
    let targets: Vec<OpenTarget> = unix(Os::Linux, &["/bin/code", "/bin/zed"]).find().into_iter().map(|e| e.target).collect();
    let main = |preferred: Option<&str>| main_target(&OpenTargets { targets: targets.clone(), preferred: preferred.map(str::to_owned), terminal: None }).unwrap().id.clone();
    assert_eq!((main(None), main(Some("zed")), main(Some("gone"))), ("vscode".into(), "zed".into(), "vscode".into()));
}

#[test]
fn says_why_a_worktree_cannot_open() {
    let chat = |state: &str, path: &str| serde_json::from_value::<SessionView>(serde_json::json!({ "workspace": { "state": state, "path": path } })).unwrap();
    assert_eq!(unavailable(&chat("removed", "/t")), Some("The worktree was removed"));
    assert_eq!(unavailable(&chat("preparing", "")), Some("The worktree is being prepared"));
    assert_eq!(unavailable(&chat("ready", "")), Some("This chat has no worktree yet"));
    assert_eq!(unavailable(&chat("ready", "/t")), None);
}

#[test]
fn a_launcher_that_fails_at_once_is_an_error() {
    let (command, args) = if cfg!(windows) { ("cmd.exe", ["/d", "/c", "exit 3"].as_slice()) } else { ("/bin/sh", ["-c", "exit 3"].as_slice()) };
    let spec = Spec { command: command.into(), args: args.iter().map(|a| (*a).to_owned()).collect(), via_cmd: cfg!(windows) };
    assert_eq!(launch::start(&spec, &std::env::temp_dir()), Err("launcher exited with code 3".into()));
}
