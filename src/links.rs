//! Clickable links in terminal text (click): URLs, and file paths with an optional
//! `:line[:col]` (absolute, or relative to the session's folder), opened in the browser / editor,
//! and `! command` lines (Claude Code's "type `! cmd`" suggestions), run in a new shell.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    Url(String),
    File { path: String, line: Option<u32>, col: Option<u32> },
    /// A shell command, from a line that is `! command` (or a `` `! command` `` span).
    Command(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub start: usize,
    pub end: usize,
    pub link: Link,
}

/// How an absolute path starts: a drive, or on Linux also `/` and `~/` (with a name after it).
#[cfg(windows)]
macro_rules! root {
    () => {
        r"[A-Za-z]:[\\/]"
    };
}
#[cfg(windows)]
macro_rules! unix_dir {
    () => {
        ""
    };
}
#[cfg(not(windows))]
macro_rules! root {
    () => {
        r"[A-Za-z]:[\\/]|~?/"
    };
}
#[cfg(not(windows))]
macro_rules! unix_dir {
    () => {
        r"|~?/(?:[\w.@+-]+/?)+"
    };
}

fn re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(concat!(
            r#"(?P<url>https?://[^\s"'<>`\[\]{}|\\^]+)"#,
            r#"|(?P<file>(?:"#,
            root!(),
            r#"|\.{1,2}[\\/]|[\w.-]+[\\/])(?:[\w.@+-]*[\\/])*[\w.@+-]*\.[A-Za-z0-9]{1,8})(?:[:(](?P<line>\d+)(?:[:,](?P<col>\d+))?\)?)?"#,
            // A bare domain with a common ending (not .app / .rs / ...: code like self.app).
            r#"|(?P<domain>\b(?:[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?\.)+(?:com|org|net|io|dev|ai|co|gov|edu|info|xyz|me|tv|us|uk|ru|de|fr|jp|cn|ca|au)\b(?:/[^\s"'<>`\[\]{}|\\^]*)?)"#,
            // A folder: absolute or ./ ../ relative, or relative ending in a separator. After
            // `domain` so example.org/a stays a URL.
            r#"|(?P<dir>(?:[A-Za-z]:[\\/]|\.{1,2}[\\/])(?:[\w.@+-]+[\\/]?)*|(?:[\w.-]+[\\/])+"#,
            unix_dir!(),
            ")",
        ))
        .unwrap()
    })
}

/// `! command`: a whole line (after indentation), or in backticks anywhere.
fn command_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"^\s*!\s+(?P<line>\S.*?)\s*$|`!\s*(?P<tick>[^`\s][^`]*?)\s*`").unwrap())
}

/// URLs, file-like paths and `! command`s in `text` (a URL or path inside a command is part of
/// the command).
pub fn find(text: &str) -> Vec<Found> {
    let mut out = Vec::new();
    for c in command_re().captures_iter(text) {
        if let Some(m) = c.name("line").or_else(|| c.name("tick")) {
            out.push(Found { start: m.start(), end: m.end(), link: Link::Command(m.as_str().to_string()) });
        }
    }
    let commands: Vec<(usize, usize)> = out.iter().map(|f| (f.start, f.end)).collect();
    let in_command = |a: usize| commands.iter().any(|&(s, e)| a >= s && a < e);
    for c in re().captures_iter(text).filter(|c| !in_command(c.get(0).unwrap().start())) {
        if let Some(m) = c.name("url").or_else(|| c.name("domain")) {
            let bare = c.name("domain").is_some();
            if bare {
                // Not an e-mail address, part of a path / longer name, or a file like x.com.rs.
                let before = text[..m.start()].chars().last();
                let after = text[m.end()..].chars().next();
                let next_word = after == Some('.') && text[m.end() + 1..].starts_with(|ch: char| ch.is_alphanumeric());
                if before.is_some_and(|ch| "@.\\/:-_".contains(ch) || ch.is_alphanumeric()) || after.is_some_and(|ch| "@\\_".contains(ch) || ch.is_alphanumeric()) || next_word {
                    continue;
                }
            }
            // Trailing punctuation belongs to the sentence, not the URL.
            let mut u = m.as_str();
            while let Some(last) = u.chars().last() {
                let unbalanced_paren = last == ')' && u.matches('(').count() < u.matches(')').count();
                if ".,;:!?'\"".contains(last) || unbalanced_paren {
                    u = &u[..u.len() - last.len_utf8()];
                } else {
                    break;
                }
            }
            let url = if bare { format!("https://{u}") } else { u.to_string() };
            out.push(Found { start: m.start(), end: m.start() + u.len(), link: Link::Url(url) });
        } else if let Some(m) = c.name("file") {
            let whole = c.get(0).unwrap();
            let path = m.as_str().trim().to_string();
            // A trailing ")" of "(file.rs:12)" stays out unless it closes "file(12)".
            let end = if whole.as_str().ends_with(')') && !whole.as_str()[m.len()..].starts_with('(') { whole.end() - 1 } else { whole.end() };
            out.push(Found {
                start: m.start(),
                end,
                link: Link::File { path, line: c.name("line").and_then(|l| l.as_str().parse().ok()), col: c.name("col").and_then(|l| l.as_str().parse().ok()) },
            });
        } else if let Some(m) = c.name("dir") {
            // A folder is a File link too; the view opens one that resolves to a folder in Explorer.
            let d = m.as_str().trim_end_matches(['.', ',', ';', '!', '?']);
            let d = if d.is_empty() || d.ends_with(':') { m.as_str() } else { d };
            if d.contains(['\\', '/']) {
                out.push(Found { start: m.start(), end: m.start() + d.len(), link: Link::File { path: d.to_string(), line: None, col: None } });
            }
        }
    }
    out
}

/// `path` with a leading `~/` as the home folder (Linux).
pub fn expand_home(path: &str) -> PathBuf {
    match path.strip_prefix("~/").filter(|_| cfg!(not(windows))).zip(crate::platform::home()) {
        Some((rest, home)) => home.join(rest),
        None => PathBuf::from(path),
    }
}

/// Resolves a file link against the session folder; None when it doesn't exist.
pub fn resolve(path: &str, cwd: &Path) -> Option<PathBuf> {
    let p = expand_home(path);
    let full = if p.is_absolute() { p } else { cwd.join(p) };
    full.exists().then_some(full)
}

/// The command line that runs a script file (Ctrl+click on its link), or None when the file
/// isn't a script. It works the same typed into any of the shells.
#[cfg(not(windows))]
pub fn script_command(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let run = match ext.as_str() {
        "sh" | "bash" => "bash",
        "zsh" => "zsh",
        "fish" => "fish",
        "py" => "python3",
        "ps1" => "pwsh -File",
        _ => return None,
    };
    Some(format!("{run} {}", crate::platform::sh_quote(&path.display().to_string())))
}

/// The command line that runs a script file (Ctrl+click on its link), or None when the file
/// isn't a script. It works the same typed into PowerShell, cmd or bash.
#[cfg(windows)]
pub fn script_command(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let f = path.display();
    Some(match ext.as_str() {
        "ps1" => format!("powershell -ExecutionPolicy Bypass -File \"{f}\""),
        "cmd" | "bat" => format!("cmd /c \"{f}\""),
        "py" => format!("python \"{f}\""),
        "vbs" | "js" => format!("cscript //nologo \"{f}\""),
        "sh" => format!("bash \"{f}\""),
        _ => return None,
    })
}

/// Files that aren't text (programs, archives, documents, media): Ctrl+click on their link shows
/// them in the file manager instead of opening them in the editor.
pub fn is_binary(path: &Path) -> bool {
    const EXTS: &[&str] = &[
        "exe", "dll", "msi", "msix", "appx", "sys", "lib", "obj", "pdb", "bin", "dat", "pak", "iso", "img", "vhd", "vhdx", //
        "zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "xz", "zst", "cab", "jar", "nupkg", //
        "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", //
        "png", "jpg", "jpeg", "gif", "bmp", "webp", "ico", "tif", "tiff", "psd", "tga", "dds", "exr", "hdr", //
        "mp3", "wav", "ogg", "flac", "m4a", "mp4", "mkv", "avi", "mov", "webm", "wmv", //
        "ttf", "otf", "woff", "woff2", "db", "sqlite", "uasset", "umap", "fbx", "blend", "max", "ma", "mb",
    ];
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Opens a file manager window on the file's folder with the file selected.
pub use crate::platform::reveal as reveal_in_explorer;

/// The first of these programs that's on PATH.
fn first_on_path(names: &[&'static str]) -> Option<&'static str> {
    names.iter().copied().find(|n| crate::session::find_on_path(n).is_some())
}

/// VS Code's and Rider's command (Linux packages differ in the name).
fn vscode() -> Option<&'static str> {
    first_on_path(if cfg!(windows) { &["code.cmd", "code.exe"] } else { &["code", "code-oss", "codium", "vscodium"] })
}

fn rider() -> Option<&'static str> {
    first_on_path(if cfg!(windows) { &["rider.cmd", "rider64.exe"] } else { &["rider", "rider.sh"] })
}

/// Opens a URL in the default browser.
pub fn open_url(url: &str) {
    if let Err(e) = crate::platform::open_url(url) {
        crate::dlog!("open {url}: {e}");
    }
}

/// Opens a file in the app associated with its type (a click on a non-script file link).
pub use crate::platform::open_path as open_default;

/// Editors offered in Options. "auto" = VS Code if installed, else Rider, else the default app.
pub const EDITORS: &[(&str, &str)] = &[("auto", "Automatic (VS Code, then Rider, then the default app)"), ("vscode", "VS Code"), ("rider", "Rider"), ("default", "Default app for the file type"), ("custom", "Custom command")];

/// Opens a file at a line in the chosen editor. `custom` may use {file}, {line}, {col}.
pub fn open_file(path: &Path, line: Option<u32>, col: Option<u32>, editor: &str, custom: &str) -> Result<(), String> {
    use crate::platform::{no_window, shell_command, spawn_detached};
    let file = path.display().to_string();
    let (l, c) = (line.unwrap_or(1), col.unwrap_or(1));
    let editor = match editor {
        "auto" if vscode().is_some() => "vscode",
        "auto" if rider().is_some() => "rider",
        "auto" => "default",
        e => e,
    };
    let spawn = |program: &str, args: Vec<String>| {
        // On Windows through cmd: the editors' commands there are .cmd files.
        let mut cmd = std::process::Command::new(if cfg!(windows) { "cmd.exe" } else { program });
        if cfg!(windows) {
            cmd.args(["/c", program]);
        }
        spawn_detached(no_window(cmd.args(args)))
    };
    match editor {
        "vscode" => spawn(vscode().filter(|_| cfg!(not(windows))).unwrap_or("code"), vec!["-g".into(), format!("{file}:{l}:{c}")]),
        "rider" => spawn(rider().filter(|_| cfg!(not(windows))).unwrap_or("rider"), vec!["--line".into(), l.to_string(), "--column".into(), c.saturating_sub(1).to_string(), file]),
        "custom" if !custom.trim().is_empty() => {
            let cmd = custom.replace("{file}", &file).replace("{line}", &l.to_string()).replace("{col}", &c.to_string());
            spawn_detached(&mut shell_command(&cmd))
        }
        // Opening a script through its file association would run it: use Notepad. (On Linux
        // xdg-open opens it in a text editor.)
        _ if cfg!(windows) && script_command(path).is_some() => {
            spawn_detached(std::process::Command::new("notepad.exe").arg(&file))
        }
        _ => open_default(path),
    }
}

/// The GitHub page of the git repository containing `dir` (its `origin` remote, else the first
/// remote on github.com); None when it isn't a git repository or isn't on GitHub. Reads the git
/// config directly (no git process), following worktree / submodule `.git` files.
pub fn github_page(dir: &Path) -> Option<String> {
    let git_dir = dir.ancestors().find_map(|d| {
        let g = d.join(".git");
        if g.is_dir() {
            return Some(g);
        }
        // Worktrees and submodules: a `.git` file with "gitdir: <path>".
        let text = std::fs::read_to_string(&g).ok()?;
        let p = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
        Some(if p.is_absolute() { p } else { d.join(p) })
    })?;
    // A worktree's config lives in the main repository (its `commondir`).
    let common = std::fs::read_to_string(git_dir.join("commondir")).ok().map(|c| {
        let p = PathBuf::from(c.trim());
        if p.is_absolute() { p } else { git_dir.join(p) }
    });
    let config = std::fs::read_to_string(common.unwrap_or(git_dir).join("config")).ok()?;
    let remotes = remote_urls(&config);
    remotes.iter().find(|(n, _)| n == "origin").into_iter().chain(remotes.iter()).find_map(|(_, u)| github_web_url(u))
}

/// (remote name, url) pairs from a git config file.
fn remote_urls(config: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut remote: Option<String> = None;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            remote = line.strip_prefix("[remote \"").and_then(|r| r.strip_suffix("\"]")).map(str::to_string);
        } else if let (Some(name), Some((k, v))) = (&remote, line.split_once('=')) {
            if k.trim().eq_ignore_ascii_case("url") {
                out.push((name.clone(), v.trim().trim_matches('"').to_string()));
            }
        }
    }
    out
}

/// https://github.com/owner/repo for a GitHub remote URL (https, ssh or scp-style).
fn github_web_url(url: &str) -> Option<String> {
    let rest = url.strip_prefix("git@github.com:").or_else(|| {
        let after_scheme = url.split_once("://")?.1;
        let host_path = after_scheme.rsplit_once('@').map_or(after_scheme, |(_, h)| h);
        let (host, path) = host_path.split_once('/')?;
        // Host may carry a port (ssh://git@github.com:22/...).
        host.split(':').next()?.eq_ignore_ascii_case("github.com").then_some(path)
    })?;
    let path = rest.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let mut parts = path.split('/').filter(|s| !s.is_empty());
    let (owner, repo) = (parts.next()?, parts.next()?);
    Some(format!("https://github.com/{owner}/{repo}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_urls() {
        for u in ["https://github.com/a/b.git", "https://github.com/a/b", "git@github.com:a/b.git", "ssh://git@github.com/a/b.git", "ssh://git@github.com:22/a/b", "https://user:tok@github.com/a/b/"] {
            assert_eq!(github_web_url(u).as_deref(), Some("https://github.com/a/b"), "{u}");
        }
        assert_eq!(github_web_url("https://gitlab.com/a/b.git"), None);
        assert_eq!(github_web_url("git@example.com:a/b.git"), None);
        let cfg = "[core]\n\tbare = false\n[remote \"upstream\"]\n\turl = https://github.com/up/x.git\n[remote \"origin\"]\n\turl = git@github.com:me/x.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n";
        let r = remote_urls(cfg);
        assert_eq!(r.len(), 2);
        assert_eq!(r.iter().find(|(n, _)| n == "origin").and_then(|(_, u)| github_web_url(u)).as_deref(), Some("https://github.com/me/x"));
    }

    #[test]
    fn urls() {
        let f = find("see https://example.com/a?b=1, and (https://x.org/p).");
        assert_eq!(f[0].link, Link::Url("https://example.com/a?b=1".into()));
        assert_eq!(f[1].link, Link::Url("https://x.org/p".into()));
    }

    #[test]
    fn files_with_lines() {
        let f = find(r"error at src\app.rs:123:7 and C:\Work\x.txt (lib/mod.rs:9)");
        assert_eq!(f[0].link, Link::File { path: r"src\app.rs".into(), line: Some(123), col: Some(7) });
        assert_eq!(f[1].link, Link::File { path: r"C:\Work\x.txt".into(), line: None, col: None });
        assert_eq!(f[2].link, Link::File { path: "lib/mod.rs".into(), line: Some(9), col: None });
        let t = r"(lib/mod.rs:9)";
        let g = find(t);
        assert_eq!(&t[g[0].start..g[0].end], "lib/mod.rs:9");
    }

    #[test]
    fn folders() {
        let t = r"files are in X:\Work\foot-setups\. and ../up/ or src/ here";
        let f = find(t);
        let got: Vec<&str> = f.iter().map(|f| &t[f.start..f.end]).collect();
        assert_eq!(got, [r"X:\Work\foot-setups\", "../up/", "src/"]);
        assert_eq!(find("see example.org/a/b")[0].link, Link::Url("https://example.org/a/b".into()));
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_paths() {
        let t = "at /home/me/src/app.rs:12:3, ~/notes/todo.txt and /usr/share or a / b";
        let got: Vec<&str> = find(t).iter().map(|f| &t[f.start..f.end]).collect();
        assert_eq!(got, ["/home/me/src/app.rs:12:3", "~/notes/todo.txt", "/usr/share"]);
        assert_eq!(find(t)[0].link, Link::File { path: "/home/me/src/app.rs".into(), line: Some(12), col: Some(3) });
        assert_eq!(find("see https://x.org/a/b.rs")[0].link, Link::Url("https://x.org/a/b.rs".into()));
        assert_eq!(expand_home("~/a"), crate::platform::home().unwrap().join("a"));
        assert_eq!(script_command(Path::new("/a b/run.sh")).as_deref(), Some("bash '/a b/run.sh'"));
    }

    #[test]
    fn bare_domains() {
        let t = "so tcpxp.com should open, see example.org/a/b. Mail me@x.com";
        let f = find(t);
        let urls: Vec<&Link> = f.iter().map(|f| &f.link).collect();
        assert_eq!(urls, [&Link::Url("https://tcpxp.com".into()), &Link::Url("https://example.org/a/b".into())]);
        assert_eq!(&t[f[0].start..f[0].end], "tcpxp.com");
        assert!(find(r"self.app.run(); main.rs; x.com.rs; std.io_err").is_empty());
        assert_eq!(find("https://a.com/x").len(), 1);
    }

    #[test]
    fn commands() {
        let f = find("  ! cargo run --release   ");
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].link, Link::Command("cargo run --release".into()));
        assert_eq!(find("type `! git log src/main.rs` here")[0].link, Link::Command("git log src/main.rs".into()));
        assert!(find("Done! it works").is_empty());
        assert!(find("!important").is_empty());
    }
}
