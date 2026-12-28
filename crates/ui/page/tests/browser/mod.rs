//! A page run in Falkon offscreen, for this crate's tests: driven by `tools/cdp.py`, with its home
//! and every `XDG_` folder in a scratch of the test's own, and no display, nor the session's bus.

use std::fs;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Whether these tests were asked for, saying so when not.
pub fn asked() -> bool {
    let asked = std::env::var_os("SUITE_PAGE_TEST").is_some();
    if !asked {
        eprintln!("skipped: set SUITE_PAGE_TEST=1 to run it in Falkon, offscreen");
    }
    asked
}

/// Falkon, ended by its own pid however the test ends.
struct Browser(Child);

impl Drop for Browser {
    fn drop(&mut self) {
        // SAFETY: a signal to our own child, by its pid.
        unsafe { libc::kill(self.0.id() as i32, libc::SIGTERM) };
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(10) {
            if self.0.try_wait().ok().flatten().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn folder(root: &Path, name: &str) -> PathBuf {
    let d = root.join(name);
    fs::create_dir_all(&d).unwrap();
    fs::set_permissions(&d, fs::Permissions::from_mode(0o700)).unwrap();
    d
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// Runs `steps`, `cdp.py`'s, on the pages in `files` (each a name and what's in it, the first the
/// one opened), and gives what it said. A step's `{root}` is where the pages are, as a URL.
/// Screenshots go in `shots`, or in the scratch, which is gone when it passes.
pub fn run(name: &str, files: &[(&str, &str)], steps: &[String], shots: Option<PathBuf>) -> String {
    let root = std::env::temp_dir().join(format!("ui-page-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let home = folder(&root, "home");
    let kept = shots.unwrap_or_else(|| folder(&root, "shots"));
    for (file, what) in files {
        fs::write(root.join(file), what).unwrap();
    }
    let at = format!("file://{}", root.display());
    let port = free_port();
    let falkon = Command::new("falkon")
        .args(["--no-remote", "--private-browsing", &format!("{at}/{}", files[0].0)])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", folder(&root, "config"))
        .env("XDG_CACHE_HOME", folder(&root, "cache"))
        .env("XDG_DATA_HOME", folder(&root, "data"))
        .env("XDG_STATE_HOME", folder(&root, "state"))
        .env("XDG_RUNTIME_DIR", folder(&root, "run"))
        .env("QT_QPA_PLATFORM", "offscreen")
        .env("QTWEBENGINE_REMOTE_DEBUGGING", port.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("falkon is installed");
    let _falkon = Browser(falkon);
    let t = Instant::now();
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(t.elapsed() < Duration::from_secs(30), "Falkon didn't open its debugging port");
        std::thread::sleep(Duration::from_millis(200));
    }
    std::thread::sleep(Duration::from_secs(3));

    let steps = steps.join(",").replace("{root}", &at);
    let script = root.join("steps.json");
    fs::write(&script, format!("[{steps}]")).unwrap();
    let cdp = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../tools/cdp.py");
    let out = Command::new("timeout")
        .args(["60", "python3", "-I", cdp, &port.to_string()])
        .arg(&script)
        .arg(&kept)
        .output()
        .expect("python3");
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{said}\n{}", String::from_utf8_lossy(&out.stderr));
    for shot in steps.split("[\"shot\", \"").skip(1).filter_map(|s| s.split('"').next()) {
        assert!(kept.join(format!("{shot}.png")).exists(), "{shot}: {said}");
    }
    let _ = fs::remove_dir_all(&root);
    said
}

/// A step that runs `js` and says what it gave.
pub fn eval(js: &str) -> String {
    format!("[\"eval\", {}]", json(js))
}

/// A string as JSON writes it.
pub fn json(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 32 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
