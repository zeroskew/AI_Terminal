//! Self-update from GitHub Releases.
//!
//! The build stamps a version (build.rs: UTC "YYYY.MM.DD-HHMM"); the publish script tags the
//! release "v<version>". A check asks the GitHub API for the latest release; when its tag is newer,
//! its `ai_terminal.zip` (or a bare `ai_terminal.exe`) is downloaded into
//! %LOCALAPPDATA%\AI_Terminal\update\ and the exe unpacked there. When the app exits with an update
//! ready ("Restart now", or any normal quit), main.rs calls [`apply_on_exit`]: it writes the
//! embedded relauncher (tools/relauncher.rs) next to the download and starts it; the relauncher waits for
//! this process to end, swaps the exe and, for "Restart now", starts it again.
//!
//! On Linux the asset is `ai_terminal-linux-<arch>.zip`, fetched with curl, and there's no relauncher: a
//! running program's file can be replaced, so the exiting app does it itself. A copy it can't
//! replace (installed by a package manager) isn't updated from here.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const VERSION: &str = env!("AI_TERMINAL_VERSION");
const REPO: &str = "zeroskew/AI_Terminal";
#[cfg(windows)]
const RELAUNCHER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/relauncher.exe"));
/// The start-up check runs this long after start-up (the app settles first).
const FIRST_CHECK: Duration = Duration::from_secs(20);
/// The periodic check ("twice a day") runs this often, counted from start-up, then from the last
/// automatic check.
const PERIODIC_CHECK: Duration = Duration::from_secs(12 * 60 * 60);

/// When automatic checks run (Options > General > Updates).
pub struct Schedule {
    pub on_startup: bool,
    /// Twice a day: every PERIODIC_CHECK.
    pub periodic: bool,
}

#[derive(Clone, PartialEq)]
pub enum Status {
    Idle,
    Checking,
    /// The latest release is this one (or older): its tag.
    UpToDate(String),
    Downloading { tag: String, done: u64, total: u64 },
    /// Downloaded and unpacked; installs when the app exits.
    Ready(String),
    Failed(String),
}

static STATUS: Mutex<Status> = Mutex::new(Status::Idle);
/// The unpacked new exe, once ready.
static READY: Mutex<Option<PathBuf>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);
static LAST_AUTO: Mutex<Option<Instant>> = Mutex::new(None);
/// The exe this process was started from, recorded at start-up. There's no installer: each copy
/// of AI Terminal updates only its own exe, wherever it was launched from.
static LAUNCHED: OnceLock<PathBuf> = OnceLock::new();
/// "Restart now" (or Options' Restart) was picked: start the app again (after updating, if one is ready).
pub static RELAUNCH: AtomicBool = AtomicBool::new(false);

pub fn status() -> Status {
    STATUS.lock().unwrap().clone()
}

fn set(s: Status) {
    *STATUS.lock().unwrap() = s;
}

pub fn test_instance() -> bool {
    std::env::args().any(|a| a == "--test-instance")
}

/// Per app identity, so a test instance never touches the real app's download.
fn update_dir() -> PathBuf {
    crate::platform::state_dir().join(if test_instance() { "update-test" } else { "update" })
}

/// The exe an update replaces: the one this process was started from (recorded by [`init`]).
pub fn target_exe() -> Option<PathBuf> {
    LAUNCHED.get().cloned()
}

/// A build run from a cargo `target` folder: no automatic checks (a manual check still works).
pub fn is_dev_build() -> bool {
    target_exe().is_none_or(|p| p.components().any(|c| c.as_os_str().eq_ignore_ascii_case("target")))
}

/// Whether an update can replace the running exe (on Linux it may belong to a package).
fn can_update() -> bool {
    #[cfg(windows)]
    {
        true
    }
    #[cfg(not(windows))]
    {
        target_exe().is_some_and(|p| crate::winsys::can_replace(&p))
    }
}

/// The release asset with this platform's build, and the exe's name in it.
fn asset_names() -> (String, &'static str) {
    if cfg!(windows) {
        ("ai_terminal.zip".into(), "ai_terminal.exe")
    } else {
        (format!("ai_terminal-linux-{}.zip", std::env::consts::ARCH), "ai_terminal")
    }
}

/// "v2026.11.15-2342" → 202611152342, for comparing versions.
fn version_number(v: &str) -> u64 {
    v.chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0)
}

/// At start-up: records which exe is running (the only file an update replaces) and removes
/// what earlier updates left behind (the relauncher, old downloads).
pub fn init() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = LAUNCHED.set(exe);
    }
    let dir = update_dir();
    std::thread::spawn(move || {
        // The relauncher may still be finishing after starting us again.
        std::thread::sleep(Duration::from_secs(5));
        #[cfg(windows)]
        if let Ok(rd) = std::fs::read_dir(relauncher_dir()) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_lowercase();
                if n.starts_with("relauncher") && n.ends_with(".exe") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        if READY.lock().unwrap().is_some() {
            return;
        }
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                if name.ends_with(".exe") || name.ends_with(".bin") || name.ends_with(".zip") || name.ends_with(".part") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    });
}

/// Called every frame: starts an automatic check when one is due.
pub fn auto_check(ctx: &egui::Context, enabled: bool, schedule: &Schedule) {
    if !enabled || is_dev_build() || !can_update() || BUSY.load(Ordering::Relaxed) || READY.lock().unwrap().is_some() {
        return;
    }
    let every = schedule.periodic.then_some(PERIODIC_CHECK);
    let mut last = LAST_AUTO.lock().unwrap();
    // How long until the next automatic check (zero = due now; None = none planned).
    let wait = match *last {
        Some(t) => every.map(|e| e.saturating_sub(t.elapsed())),
        None => {
            let up = Duration::from_secs_f64(ctx.input(|i| i.time).max(0.0));
            let startup = schedule.on_startup.then(|| FIRST_CHECK.saturating_sub(up));
            let periodic = every.map(|e| e.saturating_sub(up));
            startup.into_iter().chain(periodic).min()
        }
    };
    match wait {
        Some(w) if w.is_zero() => {
            *last = Some(Instant::now());
            drop(last);
            check(ctx);
        }
        // Wake up for it even if nothing else repaints by then.
        Some(w) => ctx.request_repaint_after(w),
        None => {}
    }
}

/// Checks for (and downloads) a newer release on a thread. Nothing if one is running or an update
/// is already downloaded.
pub fn check(ctx: &egui::Context) {
    if READY.lock().unwrap().is_some() || BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    set(Status::Checking);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = run_check(&ctx);
        set(match r {
            Ok(s) => s,
            Err(e) => {
                crate::dlog!("update check failed: {e}");
                Status::Failed(e)
            }
        });
        BUSY.store(false, Ordering::SeqCst);
        ctx.request_repaint();
    });
}

fn run_check(ctx: &egui::Context) -> Result<Status, String> {
    if !can_update() {
        return Err("This copy can't replace itself (its folder is read-only, or a package manager installed it). Update it the way you installed it.".into());
    }
    #[cfg(windows)]
    if RELAUNCHER.is_empty() {
        return Err("This build has no relauncher (it couldn't be compiled).".into());
    }
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let body = match http::get(&url, "application/vnd.github+json", &mut |_, _| {}) {
        Ok(b) => b,
        Err(http::Error::Status(404)) => return Err("No release is published yet.".into()),
        Err(http::Error::Status(403 | 429)) => return Err("GitHub's rate limit was hit; try again later.".into()),
        Err(e) => return Err(e.to_string()),
    };
    let json: serde_json::Value = serde_json::from_slice(&body).map_err(|e| format!("Unexpected reply from GitHub: {e}"))?;
    let tag = json["tag_name"].as_str().ok_or("The latest release has no tag.")?.to_string();
    if version_number(&tag) <= version_number(VERSION) {
        return Ok(Status::UpToDate(tag));
    }
    let assets = json["assets"].as_array().cloned().unwrap_or_default();
    let find = |name: &str| assets.iter().find(|a| a["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)));
    let (zip_name, exe_name) = asset_names();
    let (asset, zipped) = match (find(exe_name).filter(|_| cfg!(windows)), find(&zip_name)) {
        (Some(a), _) => (a, false),
        (None, Some(a)) => (a, true),
        _ => return Err(format!("Release {tag} has no {zip_name}.")),
    };
    let dl = asset["browser_download_url"].as_str().ok_or("The release asset has no download link.")?.to_string();
    let size = asset["size"].as_u64().unwrap_or(0);

    set(Status::Downloading { tag: tag.clone(), done: 0, total: size });
    ctx.request_repaint();
    let mut last = Instant::now();
    let data = http::get(&dl, "application/octet-stream", &mut |done, total| {
        if last.elapsed() > Duration::from_millis(100) {
            last = Instant::now();
            set(Status::Downloading { tag: tag.clone(), done, total: if total > 0 { total } else { size } });
            ctx.request_repaint();
        }
    })
    .map_err(|e| format!("Download failed: {e}"))?;
    let exe = if zipped { zip::extract(&data, exe_name)? } else { data };
    if exe.len() < 1 << 20 || !exe.starts_with(if cfg!(windows) { b"MZ" } else { b"\x7fELF" }) {
        return Err("The downloaded file isn't a valid AI Terminal executable.".into());
    }
    let dir = update_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
    let path = dir.join(format!("ai_terminal-{}.{}", tag.trim_start_matches('v'), if cfg!(windows) { "exe" } else { "bin" }));
    let part = path.with_extension("part");
    std::fs::write(&part, &exe).and_then(|_| std::fs::rename(&part, &path)).map_err(|e| format!("Couldn't save the update: {e}"))?;
    *READY.lock().unwrap() = Some(path);
    Ok(Status::Ready(tag))
}

/// At exit (after the window closed): puts a downloaded update in place, then starts the app
/// again for "Restart now".
#[cfg(not(windows))]
pub fn apply_on_exit() {
    if let (Some(new), Some(target)) = (READY.lock().unwrap().clone(), target_exe()) {
        match replace_exe(&new, &target) {
            Ok(()) => {
                let _ = std::fs::remove_file(&new);
            }
            Err(e) => {
                eprintln!("Couldn't update {}: {e}", target.display());
                crate::dlog!("couldn't update {}: {e}", target.display());
            }
        }
    }
    if RELAUNCH.load(Ordering::Relaxed) {
        relaunch_self();
    }
}

/// Copies `new` next to `target`, then renames it over it, so `target` is always a whole file.
#[cfg(not(windows))]
fn replace_exe(new: &Path, target: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let tmp = target.with_file_name(format!(".ai_terminal-{}.new", std::process::id()));
    let r = std::fs::copy(new, &tmp).and_then(|_| std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))).and_then(|_| std::fs::rename(&tmp, target));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// At exit (after the window closed): starts the relauncher when an update is ready.
#[cfg(windows)]
pub fn apply_on_exit() {
    let Some(new) = READY.lock().unwrap().clone() else {
        // A plain Restart (no update waiting): start the same exe again.
        if RELAUNCH.load(Ordering::Relaxed) {
            relaunch_self();
        }
        return;
    };
    let Some(target) = target_exe() else { return };
    let Some(relauncher) = write_relauncher(&relauncher_dir()) else { return };
    let mut cmd = std::process::Command::new(&relauncher);
    cmd.arg(&new).arg(&target);
    if RELAUNCH.load(Ordering::Relaxed) {
        cmd.arg("--relaunch");
        if test_instance() {
            cmd.arg("--test-instance");
        }
    }
    if let Err(e) = cmd.spawn() {
        crate::dlog!("couldn't start the relauncher: {e}");
    }
}

/// Starts this exe again (the single-instance lock is already released).
fn relaunch_self() {
    let Some(exe) = target_exe().or_else(|| std::env::current_exe().ok()) else { return };
    let mut cmd = std::process::Command::new(&exe);
    if test_instance() {
        cmd.arg("--test-instance");
    }
    if let Err(e) = cmd.spawn() {
        crate::dlog!("couldn't restart {}: {e}", exe.display());
    }
}

/// %TEMP%\AI_Terminal (test instance: its `test` subfolder): the relauncher runs from here.
#[cfg(windows)]
fn relauncher_dir() -> PathBuf {
    let d = std::env::temp_dir().join("AI_Terminal");
    if test_instance() {
        d.join("test")
    } else {
        d
    }
}

#[cfg(windows)]
fn write_relauncher(dir: &Path) -> Option<PathBuf> {
    let _ = std::fs::create_dir_all(dir);
    // A copy may still be running from the last update; then use another name.
    for name in ["relauncher.exe".to_string(), format!("relauncher-{}.exe", std::process::id())] {
        let p = dir.join(name);
        if std::fs::write(&p, RELAUNCHER).is_ok() {
            return Some(p);
        }
    }
    None
}

/// "2.4 MB"
pub fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1048576.0)
}

mod zip {
    /// One file out of a zip (stored or deflated), found by name through the central directory.
    pub fn extract(data: &[u8], want: &str) -> Result<Vec<u8>, String> {
        let bad = || "The downloaded zip is damaged.".to_string();
        let u16_at = |o: usize| data.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).ok_or_else(bad);
        let u32_at = |o: usize| data.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or_else(bad);
        // End of central directory: the last "PK\5\6".
        let eocd = (0..data.len().saturating_sub(21)).rev().find(|&i| data[i..].starts_with(b"PK\x05\x06")).ok_or_else(bad)?;
        let entries = u16_at(eocd + 10)?;
        let mut p = u32_at(eocd + 16)?;
        for _ in 0..entries {
            if !data.get(p..).is_some_and(|d| d.starts_with(b"PK\x01\x02")) {
                return Err(bad());
            }
            let method = u16_at(p + 10)?;
            let csize = u32_at(p + 20)?;
            let usize_ = u32_at(p + 24)?;
            let (nlen, xlen, clen) = (u16_at(p + 28)?, u16_at(p + 30)?, u16_at(p + 32)?);
            let local = u32_at(p + 42)?;
            let name = String::from_utf8_lossy(data.get(p + 46..p + 46 + nlen).ok_or_else(bad)?).to_string();
            p += 46 + nlen + xlen + clen;
            let base = name.rsplit(['/', '\\']).next().unwrap_or(&name);
            if !base.eq_ignore_ascii_case(want) {
                continue;
            }
            if !data.get(local..).is_some_and(|d| d.starts_with(b"PK\x03\x04")) {
                return Err(bad());
            }
            let start = local + 30 + u16_at(local + 26)? + u16_at(local + 28)?;
            let raw = data.get(start..start + csize).ok_or_else(bad)?;
            let out = match method {
                0 => raw.to_vec(),
                8 => miniz_oxide::inflate::decompress_to_vec(raw).map_err(|_| bad())?,
                m => return Err(format!("The zip uses an unsupported compression method ({m}).")),
            };
            if out.len() != usize_ {
                return Err(bad());
            }
            return Ok(out);
        }
        Err(format!("{want} isn't in the downloaded zip."))
    }
}

#[cfg(not(windows))]
mod http {
    use std::io::Read;
    use std::process::{Command, Stdio};

    #[derive(Debug)]
    pub enum Error {
        Status(u32),
        Net(String),
    }

    impl std::fmt::Display for Error {
        fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            match self {
                Error::Status(s) => write!(f, "the server answered HTTP {s}"),
                Error::Net(s) => write!(f, "{s}"),
            }
        }
    }

    /// GET over HTTPS with curl (redirects followed); `progress(done, 0)` while reading the
    /// body (the total isn't known here).
    pub fn get(url: &str, accept: &str, progress: &mut dyn FnMut(u64, u64)) -> Result<Vec<u8>, Error> {
        let mut child = Command::new("curl")
            .args(["-sSL", "--proto", "=https", "--proto-redir", "=https", "--connect-timeout", "15", "--speed-limit", "1", "--speed-time", "30"])
            .args(["-A", "AI-Terminal-Updater", "-H", &format!("Accept: {accept}"), "-H", "X-GitHub-Api-Version: 2022-11-28"])
            // The status goes to stderr, after any error message.
            .args(["-w", "%{stderr}\n%{http_code}", "--", url])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Error::Net(if e.kind() == std::io::ErrorKind::NotFound { "curl isn't installed".into() } else { format!("curl: {e}") }))?;
        let mut pipe = child.stdout.take().unwrap();
        let mut out = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        while let Ok(n) = pipe.read(&mut buf) {
            if n == 0 {
                break;
            }
            out.extend_from_slice(&buf[..n]);
            progress(out.len() as u64, 0);
        }
        let end = child.wait_with_output().map_err(|e| Error::Net(format!("curl: {e}")))?;
        let err = String::from_utf8_lossy(&end.stderr);
        let (msg, code) = err.trim_end().rsplit_once('\n').unwrap_or(("", err.trim()));
        if !end.status.success() {
            return Err(Error::Net(format!("Network error: {}", msg.trim())));
        }
        match code.trim().parse() {
            Ok(200) => Ok(out),
            Ok(s) => Err(Error::Status(s)),
            Err(_) => Err(Error::Net("curl gave no status".into())),
        }
    }
}

#[cfg(windows)]
mod http {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Networking::WinHttp::*;

    #[derive(Debug)]
    pub enum Error {
        Status(u32),
        Net(String),
    }

    impl std::fmt::Display for Error {
        fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            match self {
                Error::Status(s) => write!(f, "the server answered HTTP {s}"),
                Error::Net(s) => write!(f, "{s}"),
            }
        }
    }

    struct Handle(*mut core::ffi::c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn net(what: &str) -> Error {
        let e = windows::core::Error::from_thread();
        let msg = match e.code().0 as u32 & 0xffff {
            12002 => "the connection timed out".to_string(),
            12007 => "the server name couldn't be resolved (offline?)".to_string(),
            12029 | 12030 => "couldn't connect to the server".to_string(),
            12175 => "a secure connection couldn't be made".to_string(),
            _ => e.message(),
        };
        Error::Net(format!("Network error ({what}): {msg}"))
    }

    /// GET over HTTPS (redirects followed); `progress(done, total)` while reading the body.
    pub fn get(url: &str, accept: &str, progress: &mut dyn FnMut(u64, u64)) -> Result<Vec<u8>, Error> {
        let rest = url.strip_prefix("https://").ok_or_else(|| Error::Net(format!("not an https URL: {url}")))?;
        let (host, path) = rest.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((rest, "/".into()));
        unsafe {
            let session = Handle(WinHttpOpen(w!("AI-Terminal-Updater"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
            if session.0.is_null() {
                return Err(net("open"));
            }
            let _ = WinHttpSetTimeouts(session.0, 15_000, 15_000, 30_000, 30_000);
            let conn = Handle(WinHttpConnect(session.0, &HSTRING::from(host), 443, 0));
            if conn.0.is_null() {
                return Err(net("connect"));
            }
            let req = Handle(WinHttpOpenRequest(conn.0, w!("GET"), &HSTRING::from(path.as_str()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE));
            if req.0.is_null() {
                return Err(net("request"));
            }
            let headers: Vec<u16> = format!("Accept: {accept}\r\nX-GitHub-Api-Version: 2022-11-28\r\n").encode_utf16().collect();
            WinHttpSendRequest(req.0, Some(&headers), None, 0, 0, 0).map_err(|_| net("send"))?;
            WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(|_| net("response"))?;
            let number = |level: u32| -> Option<u64> {
                let mut v: u32 = 0;
                let mut len = 4u32;
                let mut idx = 0u32;
                WinHttpQueryHeaders(req.0, level | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut v as *mut u32 as _), &mut len, &mut idx).ok().map(|_| v as u64)
            };
            let status = number(WINHTTP_QUERY_STATUS_CODE).unwrap_or(0);
            if status != 200 {
                return Err(Error::Status(status as u32));
            }
            let total = number(WINHTTP_QUERY_CONTENT_LENGTH).unwrap_or(0);
            let mut out = Vec::with_capacity(total as usize);
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let mut read = 0u32;
                WinHttpReadData(req.0, buf.as_mut_ptr() as _, buf.len() as u32, &mut read).map_err(|_| net("read"))?;
                if read == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..read as usize]);
                progress(out.len() as u64, total);
            }
            if total > 0 && (out.len() as u64) < total {
                return Err(Error::Net("the download was cut short".into()));
            }
            Ok(out)
        }
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    #[test]
    fn replaces_the_exe() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ait_update_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (new, target) = (dir.join("new.bin"), dir.join("ai_terminal"));
        std::fs::write(&new, "new").unwrap();
        std::fs::write(&target, "old").unwrap();
        super::replace_exe(&new, &target).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
        assert_eq!(std::fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o755);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_errors() {
        // Refused before any connection is made: only https is allowed.
        assert!(matches!(super::http::get("http://127.0.0.1:9/", "*/*", &mut |_, _| {}), Err(super::http::Error::Net(_))));
    }
}
