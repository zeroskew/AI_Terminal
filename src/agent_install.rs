//! Where the agent CLIs in [`AGENTS`] are installed, and how to remove each copy (Options >
//! Agents). An agent can be installed more than once (say npm and the native installer);
//! each copy is listed with its own uninstall.

use std::path::{Path, PathBuf};

use crate::agents::{AgentSpec, Kind};
use crate::platform::home;
use crate::session::{extra_agent_dirs, refresh_path};

/// How a copy was installed, which decides how it's removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Method {
    /// `npm install -g <package>`.
    Npm(&'static str),
    /// `uv tool install <tool>`.
    Uv(&'static str),
    /// Claude Code's native installer (`~/.local/bin/claude.exe` + `~/.local/share/claude`).
    ClaudeNative,
    /// The Antigravity CLI installer (`%LOCALAPPDATA%\agy\bin`, added to the user PATH).
    AgyNative,
    /// Bundled with a Microsoft Store app (the Codex app): removed with the app.
    #[cfg_attr(not(windows), allow(dead_code))]
    StoreApp,
    /// Something else; the user removes it.
    Manual,
}

/// One installed copy of an agent CLI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installation {
    pub kind: Kind,
    pub path: PathBuf,
    pub method: Method,
}

impl Installation {
    pub fn how(&self) -> String {
        match self.method {
            Method::Npm(p) => format!("npm package {p}"),
            Method::Uv(t) => format!("uv tool {t}"),
            Method::ClaudeNative | Method::AgyNative => "native installer".into(),
            Method::StoreApp => "part of a Microsoft Store app".into(),
            Method::Manual => "installed another way".into(),
        }
    }

    /// The commands (bash) that remove this copy (None: it can't be removed from here).
    #[cfg(not(windows))]
    pub fn uninstall_command(&self) -> Option<String> {
        let q = |p: &Path| crate::platform::sh_quote(&p.display().to_string());
        Some(match self.method {
            Method::Npm(p) => {
                // <prefix>/lib/node_modules/<package>/…: the same prefix npm installed it with.
                let real = std::fs::canonicalize(&self.path).unwrap_or_else(|_| self.path.clone());
                let prefix = real.ancestors().find(|a| a.ends_with("lib/node_modules")).and_then(|a| a.parent()?.parent());
                match prefix {
                    Some(dir) => format!("npm uninstall -g --prefix {} {p}\n", q(dir)),
                    None => format!("npm uninstall -g {p}\n"),
                }
            }
            Method::Uv(t) => format!("uv tool uninstall {t}\n"),
            Method::ClaudeNative => {
                let data = home()?.join(".local/share/claude");
                format!("set -e\nrm -f -- {}\nrm -rf -- {}\necho 'Removed. Settings and conversations in ~/.claude are kept.'\n", q(&self.path), q(&data))
            }
            Method::AgyNative => format!("set -e\nrm -f -- {}\necho 'Removed.'\n", q(&self.path)),
            Method::StoreApp | Method::Manual => return None,
        })
    }

    /// The PowerShell commands that remove this copy (None: it can't be removed from here).
    #[cfg(windows)]
    pub fn uninstall_command(&self) -> Option<String> {
        let q = |p: &Path| format!("'{}'", p.display().to_string().replace('\'', "''"));
        let head = "$ErrorActionPreference = 'Stop'\n";
        Some(match self.method {
            Method::Npm(p) => format!("{head}npm uninstall -g {p}\nif ($LASTEXITCODE) {{ exit $LASTEXITCODE }}\n"),
            Method::Uv(t) => format!("{head}uv tool uninstall {t}\nif ($LASTEXITCODE) {{ exit $LASTEXITCODE }}\n"),
            Method::ClaudeNative => {
                let data = home()?.join(".local").join("share").join("claude");
                format!(
                    "{head}Remove-Item -LiteralPath {} -Force\nif (Test-Path -LiteralPath {data}) {{ Remove-Item -LiteralPath {data} -Recurse -Force }}\nWrite-Host 'Removed. Settings and conversations in ~/.claude are kept.'\n",
                    q(&self.path),
                    data = q(&data)
                )
            }
            Method::AgyNative => {
                // ...\agy\bin\agy.exe: remove the agy folder and its PATH entry.
                let bin = self.path.parent()?;
                let root = if bin.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin")) { bin.parent()? } else { bin };
                let staging = std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("antigravity").join("staging"));
                let mut s = format!("{head}Remove-Item -LiteralPath {} -Recurse -Force\n", q(root));
                if let Some(st) = staging {
                    s += &format!("if (Test-Path -LiteralPath {st}) {{ Remove-Item -LiteralPath {st} -Recurse -Force }}\n", st = q(&st));
                }
                s += &remove_from_user_path(bin);
                s += "Write-Host 'Removed.'\n";
                s
            }
            Method::StoreApp | Method::Manual => return None,
        })
    }
}

/// Removes `dir` from the user PATH in the registry, keeping it REG_EXPAND_SZ (unlike
/// [Environment]::SetEnvironmentVariable, which would stop %VAR% entries expanding).
#[cfg(windows)]
fn remove_from_user_path(dir: &Path) -> String {
    let d = dir.display().to_string().trim_end_matches('\\').replace('\'', "''");
    format!(
        r#"$k = Get-Item 'HKCU:\Environment'
$raw = $k.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
$keep = @($raw -split ';' | Where-Object {{ $_ -and [Environment]::ExpandEnvironmentVariables($_).TrimEnd('\') -ne '{d}' }})
$new = $keep -join ';'
if ($new -ne $raw) {{ Set-ItemProperty -Path 'HKCU:\Environment' -Name Path -Value $new -Type ExpandString; Write-Host 'Removed {d} from your PATH.' }}
"#
    )
}

#[cfg(windows)]
fn norm(p: &Path) -> String {
    crate::platform::path_key(&p.to_string_lossy())
}

#[cfg(windows)]
fn under(p: &Path, dir: &Path) -> bool {
    norm(p).starts_with(&(norm(dir) + "\\"))
}

/// The script that installs an agent (PowerShell; bash on Linux).
pub fn install_script(spec: &AgentSpec) -> String {
    if cfg!(windows) {
        return format!("$ErrorActionPreference = 'Stop'\n{}\nif ($LASTEXITCODE) {{ exit $LASTEXITCODE }}\n", spec.install);
    }
    // A distribution's npm installs into /usr, which needs root: use ~/.local then (its bin
    // folder is on PATH, or `extra_agent_dirs` finds it).
    let npm = "npm() {\n  local p; p=$(command npm prefix -g)\n  if [ -w \"$p/lib/node_modules\" ] || { [ ! -e \"$p/lib/node_modules\" ] && [ -w \"$p/lib\" ]; }; then command npm \"$@\"; else command npm \"$@\" --prefix \"$HOME/.local\"; fi\n}\n";
    format!("set -eo pipefail\n{}{}\n", if spec.npm.is_some() && spec.install.starts_with("npm ") { npm } else { "" }, spec.install)
}

/// Every copy of every agent in [`crate::agents::AGENTS`].
pub fn find_all() -> Vec<Installation> {
    refresh_path();
    let path: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    crate::agents::AGENTS.iter().flat_map(|s| find(s, &path)).collect()
}

#[cfg(not(windows))]
fn find(spec: &AgentSpec, path: &[PathBuf]) -> Vec<Installation> {
    let mut v: Vec<Installation> = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    let local_bin = home().map(|h| h.join(".local/bin"));
    for p in path.iter().map(|d| d.join(spec.exe)).chain(extra_agent_dirs(spec.exe)).filter(|p| crate::platform::is_executable(p)) {
        // What it links to tells how it was installed; the same copy can be on PATH twice
        // (/bin is /usr/bin on Fedora and Arch).
        let real = std::fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
        if seen.contains(&real) {
            continue;
        }
        let method = method_of(spec, &real, p.parent().is_some() && p.parent() == local_bin.as_deref());
        seen.push(real);
        v.push(Installation { kind: spec.kind, path: p, method });
    }
    v
}

/// How the copy whose command leads to `real` was installed. Those under /usr are left to the
/// distribution's package manager.
#[cfg(not(windows))]
fn method_of(spec: &AgentSpec, real: &Path, in_local_bin: bool) -> Method {
    let has = |part: String| real.to_string_lossy().contains(&part);
    match (spec.npm, spec.uv) {
        _ if real.starts_with("/usr") && !real.starts_with("/usr/local") => Method::Manual,
        (Some(pkg), _) if has(format!("/lib/node_modules/{pkg}/")) => Method::Npm(pkg),
        (_, Some(t)) if has(format!("/uv/tools/{t}/")) => Method::Uv(t),
        _ if spec.kind == Kind::Claude && in_local_bin && has("/.local/share/claude/".into()) => Method::ClaudeNative,
        _ if spec.kind == Kind::Antigravity && in_local_bin => Method::AgyNative,
        _ => Method::Manual,
    }
}

#[cfg(windows)]
fn find(spec: &AgentSpec, path: &[PathBuf]) -> Vec<Installation> {
    let mut v: Vec<Installation> = Vec::new();
    let mut add = |path: PathBuf, method: Method| {
        if !v.iter().any(|i| norm(&i.path) == norm(&path)) {
            v.push(Installation { kind: spec.kind, path, method });
        }
    };
    let exe = format!("{}.exe", spec.exe);
    let mut exes: Vec<PathBuf> = path.iter().map(|d| d.join(&exe)).filter(|p| p.is_file()).collect();
    exes.extend(extra_agent_dirs(spec.exe).into_iter().filter(|p| p.is_file()));
    let home = home();
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    for p in exes {
        let in_local_bin = home.as_ref().is_some_and(|h| p.parent().is_some_and(|d| norm(d) == norm(&h.join(".local").join("bin"))));
        let method = if spec.kind == Kind::Claude && in_local_bin {
            Method::ClaudeNative
        } else if spec.kind == Kind::Antigravity && local.as_ref().is_some_and(|l| under(&p, &l.join("agy"))) {
            Method::AgyNative
        } else if let (Some(t), true) = (spec.uv, in_local_bin) {
            Method::Uv(t)
        } else if let Some(pkg) = spec.npm.filter(|pkg| p.parent().is_some_and(|d| d.join("node_modules").join(pkg).is_dir())) {
            Method::Npm(pkg)
        } else {
            Method::Manual
        };
        add(p, method);
    }
    // npm shims (claude.cmd next to node_modules).
    for d in path {
        let shim = d.join(format!("{}.cmd", spec.exe));
        if shim.is_file() {
            let method = match spec.npm {
                Some(pkg) if d.join("node_modules").join(pkg).is_dir() => Method::Npm(pkg),
                _ => Method::Manual,
            };
            add(shim, method);
        }
    }
    if spec.kind == Kind::Codex {
        if let Some(exe) = crate::winsys::package_root("OpenAI.Codex_").map(|r| r.join("app").join("resources").join("codex.exe")).filter(|p| p.is_file()) {
            add(exe, Method::StoreApp);
        }
    }
    v
}

/// `-EncodedCommand` text: the script as base64 UTF-16LE (no quoting issues).
#[cfg(windows)]
pub fn encode_ps(script: &str) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn base64_utf16() {
        // "a" -> 61 00 -> YQA=
        assert_eq!(encode_ps("a"), "YQA=");
        assert_eq!(encode_ps("ab"), "YQBiAA==");
        assert_eq!(encode_ps("abc"), "YQBiAGMA");
    }

    #[cfg(not(windows))]
    #[test]
    fn how_a_copy_was_installed() {
        let spec = |k: Kind| crate::agents::AGENTS.iter().find(|s| s.kind == k).unwrap();
        let m = |k: Kind, p: &str, local: bool| method_of(spec(k), Path::new(p), local);
        assert_eq!(m(Kind::Codex, "/home/me/.local/lib/node_modules/@openai/codex/bin/codex.js", true), Method::Npm("@openai/codex"));
        assert_eq!(m(Kind::Codex, "/usr/lib/node_modules/@openai/codex/bin/codex.js", false), Method::Manual);
        assert_eq!(m(Kind::Claude, "/home/me/.local/share/claude/versions/2.1.0", true), Method::ClaudeNative);
        assert_eq!(m(Kind::Claude, "/opt/claude/claude", false), Method::Manual);
        assert_eq!(m(Kind::Kimi, "/home/me/.local/share/uv/tools/kimi-cli/bin/kimi", true), Method::Uv("kimi-cli"));
        assert_eq!(m(Kind::Antigravity, "/home/me/.local/bin/agy", true), Method::AgyNative);
        let npm = Installation { kind: Kind::Codex, path: "/h/.local/lib/node_modules/@openai/codex/bin/codex.js".into(), method: Method::Npm("@openai/codex") };
        assert_eq!(npm.uninstall_command().unwrap(), "npm uninstall -g --prefix '/h/.local' @openai/codex\n");
    }

    #[cfg(not(windows))]
    #[test]
    fn install_scripts_parse() {
        for s in crate::agents::AGENTS.iter() {
            assert!(std::process::Command::new("bash").args(["-n", "-c", &install_script(s)]).status().unwrap().success(), "{}", s.name);
        }
    }

    #[cfg(windows)]
    #[test]
    fn uninstall_commands() {
        let npm = Installation { kind: Kind::Codex, path: "C:\\n\\codex.cmd".into(), method: Method::Npm("@openai/codex") };
        assert!(npm.uninstall_command().unwrap().contains("npm uninstall -g @openai/codex"));
        let agy = Installation { kind: Kind::Antigravity, path: "C:\\L\\agy\\bin\\agy.exe".into(), method: Method::AgyNative };
        let c = agy.uninstall_command().unwrap();
        assert!(c.contains("Remove-Item -LiteralPath 'C:\\L\\agy' -Recurse"), "{c}");
        assert!(c.contains("-ne 'C:\\L\\agy\\bin'"), "{c}");
        assert!(Installation { kind: Kind::Codex, path: "x".into(), method: Method::StoreApp }.uninstall_command().is_none());
    }

    #[test]
    fn finds_something_here() {
        for i in find_all() {
            eprintln!("{:?} {} {}", i.kind, i.path.display(), i.how());
        }
    }
}
