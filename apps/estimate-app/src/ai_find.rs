//! Finding Claude Code. A program started from Finder or a desktop's menu is not given the
//! PATH a terminal has, so where Claude Code is usually put is looked at too.

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const NAME: &str = "claude";
/// How long the user's shell may take to say where it is.
const SHELL_WAIT: Duration = Duration::from_secs(4);

/// The program to run for Claude Code, if one is found on the PATH or in the usual places.
/// Quick: it only looks at files.
pub fn find() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    if let Some(found) = search(std::env::split_paths(&path)) {
        // A Mac's terminal has another PATH than this program: the file is named in full.
        // Elsewhere the name alone has always done.
        return Some(if cfg!(target_os = "macos") {
            found
        } else {
            NAME.into()
        });
    }
    search(usual_places(home().as_deref()))
}

/// The same, asking the user's own shell if it is in none of those places. That can take
/// seconds, so not on the window's thread.
pub fn find_or_ask() -> Option<PathBuf> {
    find().or_else(|| {
        let shell = std::env::var_os("SHELL").unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                "/bin/zsh".into()
            } else {
                "/bin/sh".into()
            }
        });
        ask(&shell, SHELL_WAIT)
    })
}

/// The PATH to run `program` with. Claude Code can be a script that needs Node, which is
/// beside it or in one of the usual places.
pub fn path_for(program: &Path) -> Option<OsString> {
    let beside = program.parent().filter(|d| d.is_absolute())?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::join_paths(
        std::iter::once(beside.to_path_buf())
            .chain(std::env::split_paths(&path))
            .chain(usual_places(home().as_deref())),
    )
    .ok()
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|h| h.is_absolute())
}

/// Where Claude Code's own installer, Homebrew and npm put it.
fn usual_places(home: Option<&Path>) -> Vec<PathBuf> {
    let mut places = Vec::new();
    if let Some(home) = home {
        places.push(home.join(".local/bin"));
        places.push(home.join(".claude/local"));
    }
    places.push("/opt/homebrew/bin".into());
    places.push("/usr/local/bin".into());
    if let Some(home) = home {
        for dir in [".npm-global/bin", ".volta/bin", ".bun/bin"] {
            places.push(home.join(dir));
        }
    }
    places
}

fn search(dirs: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    dirs.into_iter()
        .filter(|d| d.is_absolute())
        .map(|d| d.join(NAME))
        .find(|f| runs(f))
}

/// Whether a file is a program.
fn runs(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Ask a shell, set up as in a terminal, where the program is.
fn ask(shell: &OsStr, wait: Duration) -> Option<PathBuf> {
    use std::os::unix::process::CommandExt;
    let mut child = Command::new(shell)
        .args(["-lic", &format!("command -v {NAME}")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // A group of its own, so it can't take the terminal this was started from, if any.
        .process_group(0)
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    // Read on a thread of its own: what the shell's start-up files leave running can hold
    // the pipe open for good.
    std::thread::spawn(move || {
        let mut all = Vec::new();
        let mut part = [0; 1024];
        while let Ok(n) = out.read(&mut part) {
            if n == 0 {
                break;
            }
            all.extend_from_slice(&part[..n]);
            if tx.send(all.clone()).is_err() {
                break;
            }
        }
    });
    let until = Instant::now() + wait;
    let mut found = None;
    while found.is_none()
        && let Ok(text) = rx.recv_timeout(until.saturating_duration_since(Instant::now()))
    {
        found = answer(&String::from_utf8_lossy(&text));
    }
    let _ = child.kill();
    let _ = child.wait();
    found
}

/// The program named in what a shell said, among whatever its start-up files print. Only
/// whole lines count.
fn answer(said: &str) -> Option<PathBuf> {
    said.split_inclusive('\n')
        .filter_map(|line| line.strip_suffix('\n'))
        .map(|line| PathBuf::from(line.trim()))
        .rfind(|p| p.is_absolute() && p.file_name() == Some(OsStr::new(NAME)) && runs(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn program(file: &Path, text: &str) {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("stubup-find-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_usual_places_are_searched_in_order() {
        let home = folder("places");
        let ours = |home: &Path| {
            search(
                usual_places(Some(home))
                    .into_iter()
                    .filter(|p| p.starts_with(home)),
            )
        };
        assert_eq!(ours(&home), None);
        let npm = home.join(".npm-global/bin/claude");
        program(&npm, "");
        assert_eq!(ours(&home), Some(npm));
        // A file that can't be run, and a folder of the name, are passed over.
        std::fs::create_dir_all(home.join(".local/bin/claude")).unwrap();
        std::fs::create_dir_all(home.join(".claude/local")).unwrap();
        std::fs::write(home.join(".claude/local/claude"), "").unwrap();
        assert_eq!(ours(&home), Some(home.join(".npm-global/bin/claude")));
        std::fs::remove_dir(home.join(".local/bin/claude")).unwrap();
        program(&home.join(".local/bin/claude"), "");
        assert_eq!(ours(&home), Some(home.join(".local/bin/claude")));
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn a_shell_is_asked_but_not_waited_for() {
        let dir = folder("shell");
        let claude = dir.join("odd place/claude");
        program(&claude, "");
        // In place of the user's shell: one that prints a greeting first and leaves
        // something running that holds its output open.
        let shell = dir.join("shell");
        program(
            &shell,
            &format!(
                "#!/bin/sh\n[ \"$1\" = -lic ] || exit 1\necho Welcome\nsleep 20 &\necho '{}'\n",
                claude.display()
            ),
        );
        let began = Instant::now();
        assert_eq!(
            ask(shell.as_os_str(), Duration::from_secs(10)),
            Some(claude)
        );
        assert!(began.elapsed() < Duration::from_secs(9));
        // One that never answers is given up on.
        program(&shell, "#!/bin/sh\nexec sleep 20\n");
        let began = Instant::now();
        assert_eq!(ask(shell.as_os_str(), Duration::from_millis(300)), None);
        assert!(began.elapsed() < Duration::from_secs(9));
        // An alias is not a program.
        assert_eq!(answer("alias claude=/x/claude\n"), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_program_is_run_with_what_is_beside_it() {
        let path = path_for(Path::new("/odd/bin/claude")).unwrap();
        let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
        assert_eq!(dirs[0], Path::new("/odd/bin"));
        assert!(dirs.contains(&"/opt/homebrew/bin".into()));
        // Found by its name alone, it needs nothing.
        assert_eq!(path_for(Path::new("claude")), None);
    }
}
