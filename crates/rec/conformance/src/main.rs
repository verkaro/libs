//! rec-conformance runs scripts of protocol requests against an engine, and
//! checks the responses. It can also tap a live connection between a deck server and an engine,
//! to record what really crosses the socket.
//!
//! It never guesses a socket: the scripts change the deck, and the user's engine (at
//! `$XDG_RUNTIME_DIR/dexter.sock`) may be recording. Pass `--sock`, or `--spawn` an engine on a
//! socket of its own.

mod args;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use args::{Cmd, On};
use rec_conformance::{Engine, script};

fn main() -> ExitCode {
    let cmd = match args::command(std::env::args_os().skip(1)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("rec-conformance: {e}\n\n{}", args::USAGE);
            return ExitCode::from(2);
        }
    };
    let result = match cmd {
        Cmd::Help => {
            println!("{}", args::USAGE);
            Ok(true)
        }
        Cmd::Run { on, record, client, scripts } => {
            run(&on, record, client.as_deref().unwrap_or(script::CLIENT), &scripts)
        }
        Cmd::Tap { listen, to, out } => tap(&listen, &to, out.as_deref()),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("rec-conformance: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(on: &On, record: Option<PathBuf>, client: &str, scripts: &[PathBuf]) -> Result<bool, String> {
    if let Some(dir) = &record {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut ok = true;
    for path in scripts {
        let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let steps = script::parse_for(&text, client).map_err(|e| format!("{}:{e}", path.display()))?;
        let (engine, sock) = match on {
            On::Spawn(cmd) => {
                let e = Engine::spawn(cmd).map_err(|e| e.to_string())?;
                let sock = e.sock.clone();
                (Some(e), sock)
            }
            On::Sock(sock) => (None, sock.clone()),
        };
        let mut transcript = Vec::new();
        let result = script::run(&steps, &sock, &mut transcript);
        drop(engine);
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        match result {
            Ok(()) => println!("ok    {name}"),
            Err(e) => {
                println!("FAIL  {name}\n      {}:{e}", path.display());
                ok = false;
            }
        }
        if let Some(dir) = &record {
            let out = dir.join(format!("{name}.log"));
            fs::write(&out, transcript.join("\n") + "\n").map_err(|e| format!("{}: {e}", out.display()))?;
        }
    }
    Ok(ok)
}

fn tap(listen: &Path, to: &Path, out: Option<&Path>) -> Result<bool, String> {
    let log: Box<dyn Write + Send> = match out {
        Some(p) => Box::new(fs::File::create_new(p).map_err(|e| format!("{}: {e}", p.display()))?),
        None => Box::new(std::io::stdout()),
    };
    let log = Arc::new(Mutex::new(log));
    let l = UnixListener::bind(listen).map_err(|e| format!("{}: {e}", listen.display()))?;
    let start = Instant::now();
    eprintln!("tapping {} -> {}", listen.display(), to.display());
    for (n, client) in l.incoming().enumerate() {
        let n = n + 1;
        let client = client.map_err(|e| e.to_string())?;
        let engine = match UnixStream::connect(to) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("connection {n}: {}: {e}", to.display());
                continue;
            }
        };
        let say = {
            let log = log.clone();
            move |dir: char, line: &str| {
                let ms = start.elapsed().as_millis();
                let mut w = log.lock().unwrap();
                let _ = writeln!(w, "{ms:>7} {n}{dir} {line}");
                let _ = w.flush();
            }
        };
        say('+', "connected");
        relay(client.try_clone().unwrap(), engine.try_clone().unwrap(), '>', say.clone());
        relay(engine, client, '<', say);
    }
    Ok(true)
}

/// Copies lines from one stream to the other, logging each, until either side closes.
fn relay(from: UnixStream, mut to: UnixStream, dir: char, say: impl Fn(char, &str) + Send + 'static) {
    thread::spawn(move || {
        let mut r = BufReader::new(from);
        let mut line = String::new();
        loop {
            line.clear();
            match r.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    say(dir, line.trim_end_matches('\n'));
                    if to.write_all(line.as_bytes()).is_err() {
                        break;
                    }
                }
            }
        }
        say(dir, "closed");
        let _ = to.shutdown(std::net::Shutdown::Both);
    });
}
