//! What differs between Windows and Linux outside the window itself (that's `winsys`): where
//! files live, starting helper processes, the file manager, and comparing paths.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The app id on Linux: the .desktop file's name, the Wayland app id / X11 class, and (through
/// eframe) the settings folder.
#[cfg(not(windows))]
pub const APP_ID: &str = "ai_terminal";
#[cfg(not(windows))]
pub const APP_ID_TEST: &str = "ai_terminal_test";

/// What the desktop calls its file manager ("Open in …").
pub const FILE_MANAGER: &str = if cfg!(windows) { "Explorer" } else { "the file manager" };

/// The user's home folder.
pub fn home() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
    } else {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

/// The home folder, or the root of the file system when there is none.
pub fn home_or_root() -> PathBuf {
    home().unwrap_or_else(|| PathBuf::from(if cfg!(windows) { "C:\\" } else { "/" }))
}

/// An XDG base folder: `$var` when it's an absolute path, else `~/<fallback>`.
#[cfg(not(windows))]
fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| home().map(|h| h.join(fallback))).unwrap_or_else(std::env::temp_dir)
}

/// Events, logs, usage limits, downloads: `%LOCALAPPDATA%\AI_Terminal`, or
/// `~/.local/state/ai_terminal` on Linux.
pub fn state_dir() -> PathBuf {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("AI_Terminal")
    }
    #[cfg(not(windows))]
    {
        private(xdg("XDG_STATE_HOME", ".local/state").join("ai_terminal"))
    }
}

/// The user's own files next to the settings (pricing.json, project images):
/// `%APPDATA%\AI Terminal`, or `~/.local/share/ai_terminal` on Linux.
pub fn config_dir() -> PathBuf {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("AI Terminal")
    }
    #[cfg(not(windows))]
    {
        xdg("XDG_DATA_HOME", ".local/share").join(APP_ID)
    }
}

/// Pasted images: `%TEMP%\AI_Terminal\paste`, or `~/.cache/ai_terminal/paste` on Linux (`/tmp`
/// is shared with other users there, and is emptied at every restart).
pub fn paste_dir() -> PathBuf {
    #[cfg(windows)]
    {
        std::env::temp_dir().join("AI_Terminal").join("paste")
    }
    #[cfg(not(windows))]
    {
        private(xdg("XDG_CACHE_HOME", ".cache").join("ai_terminal")).join("paste")
    }
}

/// Creates `dir` readable by this user only (screenshots and prompts end up in there).
#[cfg(not(windows))]
fn private(dir: PathBuf) -> PathBuf {
    use std::os::unix::fs::DirBuilderExt;
    if !dir.is_dir() {
        let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir);
    }
    dir
}

/// Keeps a helper process from opening a console window (Windows only; nothing to do elsewhere).
pub fn no_window(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// A command line run by the system shell (`cmd /c`, or `sh -c`), without a console window.
pub fn shell_command(line: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("cmd.exe");
        c.arg("/c").raw_arg(line);
        no_window(&mut c);
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", line]);
        c
    }
}

/// Starts a program that lives on its own (an editor, a browser).
pub fn spawn_detached(cmd: &mut Command) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        use std::os::unix::process::CommandExt;
        use std::process::Stdio;
        // Its own process group: Ctrl+C in the terminal we were started from doesn't reach it.
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    }
    let child = cmd.spawn().map_err(|e| format!("{}: {e}", cmd.get_program().to_string_lossy()))?;
    reap(child);
    Ok(())
}

/// Waits for a child on a thread: on Linux one nobody waits for stays a zombie until we exit.
fn reap(child: std::process::Child) {
    #[cfg(not(windows))]
    {
        let mut child = child;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    #[cfg(windows)]
    drop(child);
}

/// Opens a file in its associated app, or a folder in the file manager.
pub fn open_path(path: &Path) -> Result<(), String> {
    if cfg!(windows) {
        // explorer.exe needs backslashes: given "dir\\sub/file.html" it opens Documents instead.
        spawn_detached(Command::new("explorer.exe").arg(path.display().to_string().replace('/', "\\")))
    } else {
        spawn_detached(Command::new("xdg-open").arg(path))
    }
}

/// Opens a URL in the default browser.
pub fn open_url(url: &str) -> Result<(), String> {
    spawn_detached(Command::new(if cfg!(windows) { "explorer.exe" } else { "xdg-open" }).arg(url))
}

/// Shows a file selected in its folder.
pub fn reveal(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let file = path.display().to_string().replace('/', "\\");
        spawn_detached(Command::new("explorer.exe").raw_arg(format!("/select,\"{file}\"")))
    }
    #[cfg(not(windows))]
    {
        // Every major file manager answers this D-Bus call; without one, just open the folder.
        let path = path.to_path_buf();
        std::thread::spawn(move || {
            let shown = Command::new("dbus-send")
                .args(["--session", "--print-reply", "--reply-timeout=5000", "--dest=org.freedesktop.FileManager1", "/org/freedesktop/FileManager1", "org.freedesktop.FileManager1.ShowItems"])
                .arg(format!("array:string:{}", file_uri(&path)))
                .arg("string:")
                .output()
                .is_ok_and(|o| o.status.success());
            if !shown {
                let _ = open_path(path.parent().unwrap_or(&path));
            }
        });
        Ok(())
    }
}

/// `file:///…` with everything but plain characters escaped (dbus-send splits arrays at commas).
#[cfg(not(windows))]
fn file_uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut s = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

/// Quotes a word for a POSIX shell (also right for fish).
#[cfg(not(windows))]
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// A path as text to compare with another: without a trailing separator, and on Windows also
/// without case and with one kind of slash.
pub fn path_key(p: &str) -> String {
    if cfg!(windows) {
        p.to_lowercase().replace('/', "\\").trim_end_matches('\\').to_string()
    } else {
        let t = p.trim_end_matches('/');
        if t.is_empty() && !p.is_empty() { "/".into() } else { t.to_string() }
    }
}

/// Whether the file can be run: any file on Windows (callers look for `.exe` / `.cmd` names).
pub fn is_executable(p: &Path) -> bool {
    #[cfg(windows)]
    {
        p.is_file()
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
}

/// Runs `f` with the system clipboard. On Linux the program that copied something keeps serving
/// it, so one clipboard stays open for the life of the app (dropping it would lose the copy).
pub fn with_clipboard<T>(f: impl FnOnce(&mut arboard::Clipboard) -> Result<T, String>) -> Result<T, String> {
    #[cfg(windows)]
    {
        f(&mut arboard::Clipboard::new().map_err(|e| e.to_string())?)
    }
    #[cfg(not(windows))]
    {
        static CB: std::sync::Mutex<Option<arboard::Clipboard>> = std::sync::Mutex::new(None);
        let mut cb = CB.lock().unwrap_or_else(|e| e.into_inner());
        if cb.is_none() {
            *cb = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
        }
        f(cb.as_mut().unwrap())
    }
}

/// The PATH of the user's login shell. An app started from the desktop doesn't get what
/// ~/.bashrc, ~/.zshrc or fish's config add (nvm, fnm, ~/.local/bin…), where agent CLIs often are.
/// Read once; a shell that takes too long is given up on.
#[cfg(not(windows))]
pub fn login_shell_path() -> &'static [PathBuf] {
    static PATHS: std::sync::OnceLock<Vec<PathBuf>> = std::sync::OnceLock::new();
    PATHS.get_or_init(|| read_shell_path(&user_shell(), std::time::Duration::from_secs(3)).unwrap_or_default())
}

#[cfg(not(windows))]
fn read_shell_path(shell: &str, timeout: std::time::Duration) -> Option<Vec<PathBuf>> {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    let mut cmd = Command::new(shell);
    // `env` prints PATH the same way whatever the shell (fish keeps it as a list).
    cmd.args(["-l", "-i", "-c", "echo; env"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    // Its own session: an interactive shell would otherwise fight over the terminal we were
    // started from. setsid is async-signal-safe.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = cmd.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // Read up to PATH's line and no further: something started by the shell's config may
        // keep the pipe open for good.
        let (mut all, mut buf) = (Vec::new(), [0u8; 4096]);
        while let Ok(n) = out.read(&mut buf) {
            if n == 0 {
                break;
            }
            all.extend_from_slice(&buf[..n]);
            if let Some(p) = path_line(&all, false) {
                let _ = tx.send(p);
                return;
            }
        }
        if let Some(p) = path_line(&all, true) {
            let _ = tx.send(p);
        }
    });
    let found = rx.recv_timeout(timeout).ok();
    // The whole session, so nothing a slow config started stays behind.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    reap(child);
    Some(std::env::split_paths(&found?).filter(|p| p.is_absolute()).collect())
}

/// The value of the `PATH=` line in `env` output; a last line without a newline counts only
/// once the output has `ended`.
#[cfg(not(windows))]
fn path_line(out: &[u8], ended: bool) -> Option<String> {
    let text = String::from_utf8_lossy(out);
    let whole = if ended { &text[..] } else { &text[..text.rfind('\n')?] };
    whole.lines().find_map(|l| l.strip_prefix("PATH=")).map(str::to_string)
}

/// The user's shell ($SHELL, else bash or sh).
#[cfg(not(windows))]
pub fn user_shell() -> String {
    let set = std::env::var("SHELL").ok().filter(|s| is_executable(Path::new(s)));
    set.unwrap_or_else(|| if is_executable(Path::new("/bin/bash")) { "/bin/bash".into() } else { "/bin/sh".into() })
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn uris_and_quotes() {
        assert_eq!(file_uri(Path::new("/a b/c,d.png")), "file:///a%20b/c%2Cd.png");
        assert_eq!(sh_quote("it's"), r"'it'\''s'");
    }

    #[test]
    fn path_keys_keep_case() {
        assert_eq!(path_key("/Home/Me/"), "/Home/Me");
        assert_eq!(path_key("/"), "/");
    }

    #[test]
    fn path_from_env_output() {
        assert_eq!(path_line(b"hello\nHOME=/h\nPATH=/a:/b\nX=1\n", false).as_deref(), Some("/a:/b"));
        assert_eq!(path_line(b"PATH=/a:/b", false), None);
        assert_eq!(path_line(b"PATH=/a:/b", true).as_deref(), Some("/a:/b"));
    }

    #[test]
    fn reads_a_shells_path() {
        let p = read_shell_path("/bin/sh", std::time::Duration::from_secs(20)).expect("sh prints its PATH");
        assert!(p.iter().any(|d| d.ends_with("bin")), "{p:?}");
    }
}
