//! Linux desktop integration: notifications (notify-send), start at login (XDG autostart), one
//! instance (a socket), the memory reading, and terminals for commands that run outside the app.
//! There's no tray icon, taskbar badge or progress here (`HAS_TRAY` / `HAS_TASKBAR_EXTRAS`
//! hide their options): GNOME has neither, and Wayland doesn't let an app hide and bring back
//! its own window.

use super::{push, TrayEvent, CTX};
use crate::platform::{is_executable, sh_quote, APP_ID, APP_ID_TEST};
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

// ---- window ----------------------------------------------------------------------------------

/// Not known: a drag from another window doesn't report the pointer's position.
pub fn cursor_in_main() -> Option<(f32, f32)> {
    None
}

/// Brings the window to the front. Wayland only lets the user do that, so there the desktop
/// marks the window as wanting attention instead.
pub fn show_main() {
    if let Some(ctx) = CTX.get() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        ctx.request_repaint();
    }
}

/// Only reached with a tray icon.
pub fn hide_main() {}

pub fn claim_keyboard_focus() -> bool {
    false
}

pub fn is_main_visible() -> bool {
    true
}

pub fn tray_show(ctx: &egui::Context) {
    let _ = CTX.set(ctx.clone());
}

pub fn tray_hide() {}

pub fn set_badge(_rgba: Option<(&[u8], i32)>, _description: &str) {}

pub fn set_progress_busy(_busy: bool) {}

// ---- one instance ----------------------------------------------------------------------------

/// Whether a second launch should hand off to this instance (the socket stays open either way).
static SINGLE: AtomicBool = AtomicBool::new(false);
static LISTENING: AtomicBool = AtomicBool::new(false);

/// In $XDG_RUNTIME_DIR (this user's only), else in our own private folder.
fn socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(crate::platform::state_dir);
    dir.join(format!("{}.sock", if crate::update::test_instance() { APP_ID_TEST } else { APP_ID }))
}

pub fn set_single_instance(ctx: &egui::Context, on: bool) {
    let _ = CTX.set(ctx.clone());
    SINGLE.store(on, Ordering::Relaxed);
    if !on || LISTENING.load(Ordering::Relaxed) {
        return;
    }
    // Once per run: retrying every frame wouldn't help.
    LISTENING.store(true, Ordering::Relaxed);
    let path = socket_path();
    if UnixStream::connect(&path).is_ok() {
        // Another instance (started while the option was off) has it.
        return;
    }
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else { return };
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            if !SINGLE.load(Ordering::Relaxed) {
                continue; // Closed without an answer: the other one starts normally.
            }
            let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
            let mut cmd = [0u8; 1];
            if s.read_exact(&mut cmd).is_ok() && s.write_all(b"y").is_ok() && cmd[0] == b'a' {
                push(TrayEvent::Shown);
                show_main();
            }
        }
    });
}

pub fn release_single_instance() {
    SINGLE.store(false, Ordering::Relaxed);
}

/// At start-up: if a running instance wants to be the only one, bring it to the front (unless
/// `activate` is false) and return true, so this launch exits.
pub fn hand_off_to_running_instance(activate: bool) -> bool {
    let Ok(mut s) = UnixStream::connect(socket_path()) else { return false };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let mut answer = [0u8; 1];
    s.write_all(if activate { b"a" } else { b"q" }).is_ok() && s.read_exact(&mut answer).is_ok() && answer[0] == b'y'
}

// ---- notifications ---------------------------------------------------------------------------

/// A desktop notification; clicking it opens the session.
pub fn notify(ctx: &egui::Context, title: &str, body: &str) {
    let _ = CTX.set(ctx.clone());
    // The body is markup; the title isn't.
    let body = body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let title = title.to_string();
    std::thread::spawn(move || {
        let base = |cmd: &mut Command| {
            cmd.args(["--app-name=AI Terminal", "--icon", APP_ID]).arg(format!("--hint=string:desktop-entry:{APP_ID}")).stdin(Stdio::null());
        };
        // With --action it waits until the notification is closed and prints what was clicked.
        let mut cmd = Command::new("notify-send");
        base(&mut cmd);
        match cmd.args(["--action=default=Open", "--", &title, &body]).output() {
            Ok(o) if o.status.success() => {
                if String::from_utf8_lossy(&o.stdout).trim() == "default" {
                    push(TrayEvent::NotificationClicked);
                    show_main();
                }
            }
            // An older notify-send, without actions.
            Ok(_) => {
                let mut cmd = Command::new("notify-send");
                base(&mut cmd);
                let _ = cmd.args(["--", &title, &body]).output();
            }
            Err(e) => crate::dlog!("notify-send: {e}"),
        }
    });
}

pub fn play_notification_sound() {
    std::thread::spawn(|| {
        const FILE: &str = "/usr/share/sounds/freedesktop/stereo/message.oga";
        let players: [(&str, &[&str]); 3] = [("canberra-gtk-play", &["-i", "message"]), ("pw-play", &[FILE]), ("paplay", &[FILE])];
        for (p, args) in players {
            if Command::new(p).args(args).stdin(Stdio::null()).output().is_ok_and(|o| o.status.success()) {
                return;
            }
        }
    });
}

// ---- external terminal -----------------------------------------------------------------------

/// Terminals to try, with what goes before the command they run.
const TERMINALS: [(&str, &[&str]); 11] = [
    ("xdg-terminal-exec", &[]),
    ("ptyxis", &["--new-window", "--"]),
    ("konsole", &["-e"]),
    ("gnome-terminal", &["--"]),
    ("kgx", &["--"]),
    ("alacritty", &["-e"]),
    ("kitty", &[]),
    ("foot", &[]),
    ("ghostty", &["-e"]),
    ("xfce4-terminal", &["-x"]),
    ("xterm", &["-e"]),
];

/// Opens a terminal window in `dir`, runs `cmd` in it if given, and leaves the shell open; as
/// root through sudo (which asks for the password there) with `admin`.
pub fn open_terminal(shell: &str, cmd: Option<&str>, dir: &Path, admin: bool) -> Result<(), String> {
    let (term, pre) = TERMINALS.iter().find(|(t, _)| crate::session::find_on_path(t).is_some()).ok_or("No terminal program found")?;
    let mut c = Command::new(term);
    c.args(*pre).args(terminal_command(shell, cmd, dir, admin)).current_dir(dir);
    crate::platform::spawn_detached(&mut c)
}

fn terminal_command(shell: &str, cmd: Option<&str>, dir: &Path, admin: bool) -> Vec<String> {
    // A terminal with one process for all its windows doesn't keep our working directory.
    let mut script = format!("cd {}\n", sh_quote(&dir.display().to_string()));
    if let Some(c) = cmd {
        script.push_str(c);
        script.push('\n');
    }
    script.push_str(&format!("exec {}", sh_quote(shell)));
    let mut v: Vec<String> = if admin { vec!["sudo".into()] } else { Vec::new() };
    v.extend([shell.to_string(), "-c".into(), script]);
    v
}

// ---- start at login --------------------------------------------------------------------------

fn autostart_file() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| crate::platform::home().map(|h| h.join(".config")))?;
    Some(config.join("autostart").join(format!("{APP_ID}.desktop")))
}

pub fn autostart_enabled() -> bool {
    autostart_file().is_some_and(|f| f.is_file())
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    let file = autostart_file().ok_or("No home folder")?;
    if !on {
        return match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Couldn't turn it off: {e}")),
            _ => Ok(()),
        };
    }
    let exe = crate::update::target_exe().ok_or("Can't tell where AI Terminal is installed")?;
    let text = format!("[Desktop Entry]\nType=Application\nName=AI Terminal\nIcon={APP_ID}\nExec={} --minimized\n", desktop_quote(&exe.display().to_string()));
    std::fs::create_dir_all(file.parent().unwrap_or(&file)).and_then(|_| std::fs::write(&file, text)).map_err(|e| format!("Couldn't write {}: {e}", file.display()))
}

/// One argument of a desktop entry's Exec line: quoted, with its special characters escaped
/// (twice for the backslash: the entry's own escaping comes first), and % doubled.
fn desktop_quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '`' | '$' => {
                out.push_str("\\\\");
                out.push(c);
            }
            '\\' => out.push_str("\\\\\\\\"),
            '%' => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ---- system ----------------------------------------------------------------------------------

/// Memory in use on the machine, in GB.
pub fn memory_used_gb() -> f64 {
    std::fs::read_to_string("/proc/meminfo").ok().and_then(|t| meminfo_used_kb(&t)).unwrap_or(0) as f64 / (1u64 << 20) as f64
}

fn meminfo_used_kb(text: &str) -> Option<u64> {
    let get = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse::<u64>().ok());
    Some(get("MemTotal:")?.saturating_sub(get("MemAvailable:")?))
}

/// Whether a file may be replaced (its folder can be written to and it isn't a package's).
pub fn can_replace(exe: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Some(dir) = exe.parent().and_then(|d| std::ffi::CString::new(d.as_os_str().as_bytes()).ok()) else { return false };
    // SAFETY: `dir` is a valid NUL-terminated string for the call.
    is_executable(exe) && !exe.starts_with("/usr") && unsafe { libc::access(dir.as_ptr(), libc::W_OK) } == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory() {
        assert_eq!(meminfo_used_kb("MemTotal:       1000 kB\nMemFree: 10 kB\nMemAvailable:    400 kB\n"), Some(600));
        assert!(memory_used_gb() > 0.0);
    }

    #[test]
    fn exec_line_quoting() {
        assert_eq!(desktop_quote("/opt/My App/x"), "\"/opt/My App/x\"");
        assert_eq!(desktop_quote("/a$b%"), "\"/a\\\\$b%%\"");
    }

    #[test]
    fn terminal_command_runs_in_the_folder() {
        let dir = std::env::temp_dir();
        let v = terminal_command("/bin/sh", Some("pwd; exit 7"), &dir, false);
        let o = Command::new(&v[0]).args(&v[1..]).current_dir("/").output().unwrap();
        assert_eq!(o.status.code(), Some(7));
        assert_eq!(std::fs::canonicalize(String::from_utf8_lossy(&o.stdout).trim()).unwrap(), std::fs::canonicalize(&dir).unwrap());
        assert_eq!(terminal_command("/bin/sh", None, &dir, true)[0], "sudo");
    }
}
