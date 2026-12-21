//! Just enough HTTP/1.1 for a page: one request per connection, then `Connection: close`.
//! Headers must arrive within 5 s.
//!
//! A tool's page uses [`read_head`] or [`read_request`], [`same_site`], [`respond`] and [`file`].
//! A public site brings its own limits and headers: [`read_head_within`], [`encoding`],
//! [`etag_matches`], [`respond_within`] and [`send_file`] (2026-12-20, for egzz,
//! `RFC-web-http-sites.md`).
//!
//! Moved into the suite from dexter-foley's, which had it from
//! place, from Dexter by way of the mixer (`VENDORED.md`); the byte ranges a sound is played
//! with ([`file`]) are dexter-foley's, and [`listen`] place's.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

/// The most a request's line and headers may take.
const MAX_HEADER: usize = 1 << 20;
/// The time they have, in [`read_head`]; and what a read of the socket is given once they're read.
const HEAD_TIME: Duration = Duration::from_secs(5);
/// Bodies are read up to this: a sound's tags, with room for a long description.
pub const MAX_BODY: usize = 64 << 10;

pub struct Request {
    pub method: String,
    /// Without the query.
    pub path: String,
    /// After the `?`, as it came.
    pub query: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, key: &str) -> &str {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map_or("", |(_, v)| v.as_str())
    }
}

/// Reads one request. The body is read up to [`MAX_BODY`], and only when it has a
/// Content-Length.
pub fn read_request(r: &mut BufReader<TcpStream>) -> io::Result<Request> {
    let mut req = read_head(r)?;
    read_body(r, &mut req, MAX_BODY)?;
    Ok(req)
}

/// Reads the body of a request read by [`read_head`] into [`Request::body`], up to `max`
/// bytes, and only when it has a Content-Length; the rest is left unread. For a server that
/// reads the head first, to keep the body only on the paths that want it, each with its own
/// cap (added for Dexter, 2026-11-07: 4 KiB for its commands, its uploads streamed).
pub fn read_body(r: &mut BufReader<TcpStream>, req: &mut Request, max: usize) -> io::Result<()> {
    let len: usize = req.header("Content-Length").parse().unwrap_or(0);
    if len > 0 {
        r.get_ref().set_read_timeout(Some(Duration::from_secs(10)))?;
        r.by_ref().take(len.min(max) as u64).read_to_end(&mut req.body)?;
    }
    Ok(())
}

/// Reads one request's line and headers, and leaves its body to be read: by
/// [`copy_body`], for a body too big to keep (a file sent from a page). They may take 1 MiB and
/// 5 s in all. (Until 2026-12-20 the 5 s was each read's, so a head could be dripped for ever.)
pub fn read_head(r: &mut BufReader<TcpStream>) -> io::Result<Request> {
    Ok(read_head_within(r, Limits { bytes: MAX_HEADER, time: HEAD_TIME })?)
}

/// What a request's line and headers may take: for [`read_head_within`].
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The most bytes, to the end of the empty line.
    pub bytes: usize,
    /// The time for all of it, however it comes.
    pub time: Duration,
}

/// Why [`read_head_within`] has no request to give, and what a server might answer.
#[derive(Debug)]
pub enum HeadError {
    /// Not a byte came: closed, or silent for the whole time. Best closed with nothing said. A
    /// browser opens connections before it has anything to ask, and takes an answer there for the
    /// answer to its next request (found in quire, 2026-12-20).
    Nothing,
    /// More than [`Limits::bytes`]: a 431.
    TooLong,
    /// Not all there within [`Limits::time`]: a 408.
    TooSlow,
    /// Not a request, or cut short: a 400.
    Malformed(&'static str),
    /// The system's own: there's most likely nobody to answer.
    Io(io::Error),
}

impl std::fmt::Display for HeadError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            HeadError::Nothing => f.write_str("nothing was asked"),
            HeadError::TooLong => f.write_str("the request's headers are too long"),
            HeadError::TooSlow => f.write_str("the request's headers took too long to come"),
            HeadError::Malformed(why) => f.write_str(why),
            HeadError::Io(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for HeadError {}

impl From<HeadError> for io::Error {
    fn from(e: HeadError) -> io::Error {
        let kind = match e {
            HeadError::Io(e) => return e,
            HeadError::TooSlow => io::ErrorKind::TimedOut,
            _ => io::ErrorKind::InvalidData,
        };
        io::Error::new(kind, e)
    }
}

/// Reads one request's line and headers within `limits`, and leaves its body to be read, as
/// [`read_head`] does. The time is for the whole head: one dripped a byte at a time runs out too.
/// Afterwards a read of the socket is given 5 s (2026-12-20, for egzz: a public site).
pub fn read_head_within(r: &mut BufReader<TcpStream>, limits: Limits) -> Result<Request, HeadError> {
    let got = head_within(r, limits);
    let after = r.get_ref().set_read_timeout(Some(HEAD_TIME));
    let req = got?;
    after.map_err(HeadError::Io)?;
    Ok(req)
}

fn head_within(r: &mut BufReader<TcpStream>, limits: Limits) -> Result<Request, HeadError> {
    let start = Instant::now();
    let mut total = 0;
    let first = head_line(r, limits, start, &mut total)?;
    let mut parts = first.split(' ');
    let (Some(method), Some(target), Some(version)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(HeadError::Malformed("bad request line"));
    };
    if !version.starts_with("HTTP/1.") {
        return Err(HeadError::Malformed("not HTTP/1"));
    }
    let mut headers = Vec::new();
    loop {
        let l = head_line(r, limits, start, &mut total)?;
        if l.is_empty() {
            break;
        }
        let Some((k, v)) = l.split_once(':') else {
            return Err(HeadError::Malformed("bad header"));
        };
        headers.push((k.trim().to_string(), v.trim().to_string()));
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    Ok(Request {
        method: method.to_string(),
        path: path.to_string(),
        query: query.to_string(),
        headers,
        body: Vec::new(),
    })
}

/// One line of a head, without its end. `total` is what the head has taken so far. The time left
/// is worked out before each read of the socket, not each line.
fn head_line(
    r: &mut BufReader<TcpStream>,
    limits: Limits,
    start: Instant,
    total: &mut usize,
) -> Result<String, HeadError> {
    let late = |total: usize| if total == 0 { HeadError::Nothing } else { HeadError::TooSlow };
    let mut l = Vec::new();
    loop {
        if r.buffer().is_empty() {
            let left = time_left(start, limits.time).ok_or_else(|| late(*total))?;
            r.get_ref().set_read_timeout(Some(left)).map_err(HeadError::Io)?;
        }
        let b = match r.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if timed_out(&e) => return Err(late(*total)),
            Err(e) => return Err(HeadError::Io(e)),
        };
        if b.is_empty() {
            return Err(if *total == 0 { HeadError::Nothing } else { HeadError::Malformed("bad request") });
        }
        let end = b.iter().position(|&c| c == b'\n');
        let n = end.map_or(b.len(), |k| k + 1);
        l.extend_from_slice(&b[..n]);
        r.consume(n);
        *total += n;
        if *total > limits.bytes {
            return Err(HeadError::TooLong);
        }
        if end.is_some() {
            break;
        }
    }
    let s = String::from_utf8(l).map_err(|_| HeadError::Malformed("bad request"))?;
    Ok(s.trim_end_matches(['\r', '\n']).to_string())
}

/// What's left of `time` since `start`; `None` once it has run out. Never zero, which a socket
/// won't take for a timeout.
fn time_left(start: Instant, time: Duration) -> Option<Duration> {
    time.checked_sub(start.elapsed()).filter(|d| !d.is_zero())
}

/// A socket's timeout run out: Linux says `WouldBlock`.
fn timed_out(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
}

/// A request's body, all `Content-Length` of it, written to `w` as it comes, each read given
/// 30 s; how much there was. Short of its length, an error: the sender gave up.
pub fn copy_body(r: &mut BufReader<TcpStream>, req: &Request, w: &mut impl Write) -> io::Result<u64> {
    let len: u64 = req
        .header("Content-Length")
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a body with no Content-Length"))?;
    r.get_ref().set_read_timeout(Some(Duration::from_secs(30)))?;
    let n = io::copy(&mut r.by_ref().take(len), w)?;
    if n < len {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, format!("{n} bytes of {len}")));
    }
    Ok(n)
}

/// Whether a request may come from where it says: refuses a browser's request made by another
/// site's page (its `Origin` isn't this `Host`), and a `Host` that names this machine by a
/// public domain, which only DNS rebinding would send here. The page itself, other
/// screens on the LAN (by address, `localhost`, or a local name such as `studio.local`) and
/// clients that aren't browsers (no `Origin`) all pass.
pub fn same_site(req: &Request) -> bool {
    let host = req.header("Host");
    if !host.is_empty() && !local_host(host) {
        return false;
    }
    let origin = req.header("Origin");
    origin.is_empty() || origin.strip_prefix("http://").is_some_and(|o| o.eq_ignore_ascii_case(host))
}

/// Suffixes of names on a local network: mDNS's, the reserved ones, and home routers'.
const LOCAL_SUFFIXES: [&str; 8] =
    [".localhost", ".local", ".lan", ".home", ".home.arpa", ".internal", ".localdomain", ".fritz.box"];

/// A `Host` header's name (without its port) is an address, `localhost`, a single label, this
/// machine's own name with any domain, or a name under a suffix of a local network.
fn local_host(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(v6) => return v6.split_once(']').is_some_and(|(a, _)| a.parse::<std::net::Ipv6Addr>().is_ok()),
        None => host.rsplit_once(':').map_or(host, |(n, _)| n),
    };
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    let first = name.split('.').next().unwrap_or_default();
    name.parse::<std::net::Ipv4Addr>().is_ok()
        || !name.contains('.')
        || LOCAL_SUFFIXES.iter().any(|s| name.ends_with(s))
        || std::fs::read_to_string("/proc/sys/kernel/hostname")
            .is_ok_and(|h| h.trim().eq_ignore_ascii_case(first))
}

/// A query's parameter, percent-decoded (`+` as a space).
pub fn param(query: &str, key: &str) -> Option<String> {
    let raw = query.split('&').find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))?;
    Some(decode(raw, true))
}

/// A path's piece percent-decoded, `+` left as it is (it's a space only in a query): a name
/// taken from [`Request::path`], which is kept as it came (added at BRR's review, 2026-10-31).
pub fn unescape(s: &str) -> String {
    decode(s, false)
}

fn decode(raw: &str, plus: bool) -> String {
    let b = raw.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' if plus => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                let h =
                    std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
                match h {
                    Some(v) => {
                        out.push(v);
                        i += 2;
                    }
                    None => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The encoding to send, of those `offered`, for an `Accept-Encoding` header: the one with the
/// highest `q`, the first offered where two are the same. `None` is the body as it is: nothing
/// offered is taken, or `identity` is asked for above it. A `q` that can't be read is a no.
pub fn encoding<'a>(header: &str, offered: &[&'a str]) -> Option<&'a str> {
    let asked: Vec<(&str, f32)> = header
        .split(',')
        .map(|one| {
            let mut parts = one.split(';').map(str::trim);
            let name = parts.next().unwrap_or_default();
            let q = parts.find_map(|p| p.strip_prefix("q=").or_else(|| p.strip_prefix("Q=")));
            let q =
                q.map_or(1.0, |q| q.trim().parse().ok().filter(|q| (0.0..=1.0).contains(q)).unwrap_or(0.0));
            (name, q)
        })
        .collect();
    let named = |name: &str| asked.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|&(_, q)| q);
    // Only what's above goes in front, so a tie stays with the one offered first.
    let mut best = (None, 0.0);
    for &name in offered {
        let q = named(name).or_else(|| named("*")).unwrap_or(0.0);
        if q > best.1 {
            best = (Some(name), q);
        }
    }
    if named("identity").is_some_and(|q| q > best.1) { None } else { best.0 }
}

/// Whether an `If-None-Match` header names `etag` (written with its quotes), so the answer is a
/// 304: a list, or `*` for whatever there is. A weak tag matches a strong one of the same words.
/// What follows a tag that isn't written as one isn't read: the page is sent, which is never wrong.
pub fn etag_matches(header: &str, etag: &str) -> bool {
    let etag = etag.strip_prefix("W/").unwrap_or(etag);
    let mut rest = header.trim();
    if rest == "*" {
        return true;
    }
    // Not split at the commas: a tag may have one within its quotes.
    loop {
        rest = rest.trim_start_matches([' ', '\t', ',']);
        let tag = rest.strip_prefix("W/").unwrap_or(rest);
        let Some(end) = tag.strip_prefix('"').and_then(|t| t.find('"')) else { return false };
        if &tag[..end + 2] == etag {
            return true;
        }
        rest = &tag[end + 2..];
    }
}

/// Writes a whole response and closes. HEAD gets the headers only. So does a 304, whatever `body`
/// is, and it gives no length: a length there would be the page's own, which isn't known here.
pub fn respond(w: &mut TcpStream, head_only: bool, code: u16, headers: &[(&str, &str)], body: &[u8]) {
    let bare = code == 304;
    let mut b = head(code, headers, (!bare).then_some(body.len() as u64)).into_bytes();
    let _ = w.set_write_timeout(Some(Duration::from_secs(10)));
    if !head_only && !bare {
        b.extend_from_slice(body);
    }
    let _ = w.write_all(&b);
    let _ = w.flush();
    let _ = w.shutdown(std::net::Shutdown::Write);
}

/// [`respond`] for a public site: the same bytes, sent at `pace`, and `body` sent from where it is.
/// [`respond`] copies it, so a crowd of slow readers holds a copy each: 200 stalled on a 2 MiB
/// picture took egzz from 5 MiB to 409 (measured 2026-12-20). An error is a reader that fell behind
/// (`TimedOut`) or went: the connection is to be closed.
pub fn respond_within(
    w: &mut TcpStream,
    head_only: bool,
    code: u16,
    headers: &[(&str, &str)],
    body: &[u8],
    pace: Pace,
) -> io::Result<()> {
    let bare = code == 304;
    let mut first = head(code, headers, (!bare).then_some(body.len() as u64)).into_bytes();
    let body = if head_only || bare { &[] } else { body };
    // The head and the body's start in one write, so a small page is one packet and not two.
    let (start, rest) = body.split_at(body.len().min(PIECE));
    first.extend_from_slice(start);
    write_within(w, &first, Instant::now(), pace.time)?;
    drop(first);
    for piece in rest.chunks(usize::try_from(pace.bytes).unwrap_or(usize::MAX).max(1)) {
        write_within(w, piece, Instant::now(), pace.time)?;
    }
    w.shutdown(std::net::Shutdown::Write)
}

/// An answer's status and headers, to the empty line, with the length of what follows if it's said.
fn head(code: u16, headers: &[(&str, &str)], length: Option<u64>) -> String {
    let reason = match code {
        200 => "OK",
        206 => "Partial Content",
        304 => "Not Modified",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        416 => "Range Not Satisfiable",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    };
    let mut out = format!("HTTP/1.1 {code} {reason}\r\n");
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(n) = length {
        out.push_str(&format!("Content-Length: {n}\r\n"));
    }
    out.push_str("Connection: close\r\n\r\n");
    out
}

/// The head of an answer whose body follows as it's made, its length unknown: the body ends
/// when the connection closes.
pub fn stream_head(w: &mut TcpStream, headers: &[(&str, &str)]) -> io::Result<()> {
    let mut out = "HTTP/1.1 200 OK\r\n".to_string();
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("Cache-Control: no-store\r\nConnection: close\r\n\r\n");
    w.set_write_timeout(Some(Duration::from_secs(60)))?;
    w.write_all(out.as_bytes())
}

/// `Content-Disposition` for a file the browser saves as `name`.
pub fn attachment(name: &str) -> String {
    let plain: String =
        name.chars().map(|c| if c.is_ascii_graphic() || c == ' ' { c } else { '_' }).collect();
    let plain = plain.replace(['"', '\\'], "_");
    let encoded: String = name
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{encoded}")
}

/// A file, whole or the one byte range asked for (`Range: bytes=A-B`, `A-` or `-N`), so a
/// browser can seek in a sound while it plays. The body is read and sent a piece at a time
/// (2026-11-02, for Tape's renders: a long stem's is over a gigabyte), so it takes no more
/// memory than a piece, however long the file.
pub fn file(w: &mut TcpStream, req: &Request, path: &std::path::Path, content_type: &str) {
    let head_only = req.method == "HEAD";
    let Ok(mut f) = std::fs::File::open(path) else { return error(w, 404, "not found", &[]) };
    let Ok(len) = f.metadata().map(|m| m.len()) else { return error(w, 500, "unreadable", &[]) };
    let (code, from, to) = match range(req.header("Range"), len) {
        Some(Some((a, b))) => (206, a, b),
        Some(None) => {
            let all = format!("bytes */{len}");
            return error(w, 416, "no such range", &[("Content-Range", &all)]);
        }
        None => (200, 0, len.saturating_sub(1)),
    };
    let n = if len == 0 { 0 } else { to + 1 - from };
    if !head_only && io::Seek::seek(&mut f, io::SeekFrom::Start(from)).is_err() {
        return error(w, 500, "unreadable", &[]);
    }
    let cr = format!("bytes {from}-{to}/{len}");
    let mut h =
        vec![("Content-Type", content_type), ("Accept-Ranges", "bytes"), ("Cache-Control", "no-cache")];
    if code == 206 {
        h.push(("Content-Range", &cr));
    }
    // The length is the range's; HEAD gets no body.
    let out = head(code, &h, Some(n));
    let _ = w.set_write_timeout(Some(Duration::from_secs(60)));
    if w.write_all(out.as_bytes()).is_err() || head_only {
        return;
    }
    // A file cut short while it's sent ends the connection early: the browser has fewer bytes
    // than it was told, and says the download failed.
    let _ = io::copy(&mut io::Read::by_ref(&mut f).take(n), w);
    let _ = w.flush();
    let _ = w.shutdown(std::net::Shutdown::Write);
}

/// How fast a reader has to take what [`send_file`] or [`respond_within`] sends: each `bytes` of it
/// within `time`.
/// There's no limit on the whole, so a slow reader is waited for and a stalled one isn't.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    pub bytes: u64,
    pub time: Duration,
}

/// What a connection holds at once of what it's sent.
const PIECE: usize = 16 << 10;

/// An open file, from its start, for a `GET` or a `HEAD`: with the caller's `headers`
/// (`Content-Type` and `Cache-Control` among them) and its `etag`, written with its quotes, or
/// empty for none. A `GET` may ask for one byte range; with an `If-Range`, only while that is this
/// very `etag`, and a strong one, and otherwise the whole file goes. `If-None-Match` is the
/// caller's to ask about first ([`etag_matches`]). A range past the end is a 416, without the
/// caller's headers, which are the file's.
///
/// An error is a reader that fell behind `pace` (`TimedOut`) or went, or a file that couldn't be
/// read or was cut short: the connection is to be closed, so the reader sees it has too little.
/// (2026-12-20, for egzz: a public site. [`file`] is a tool's page's.)
pub fn send_file(
    w: &mut TcpStream,
    req: &Request,
    f: &mut std::fs::File,
    headers: &[(&str, &str)],
    etag: &str,
    pace: Pace,
) -> io::Result<()> {
    let head_only = req.method == "HEAD";
    let len = match f.metadata() {
        Ok(m) => m.len(),
        Err(e) => {
            respond(w, head_only, 500, &[], b"");
            return Err(e);
        }
    };
    let if_range = req.header("If-Range");
    let same = if_range.is_empty() || (etag.starts_with('"') && if_range == etag);
    // HTTP has ranges for GET alone.
    let asked = if same && !head_only { range(req.header("Range"), len) } else { None };
    let (code, from, n) = match asked {
        Some(Some((a, b))) => (206, a, b + 1 - a),
        Some(None) => {
            error(w, 416, "no such range", &[("Content-Range", &format!("bytes */{len}"))]);
            return Ok(());
        }
        None => (200, 0, len),
    };
    if let Err(e) = io::Seek::seek(f, io::SeekFrom::Start(from)) {
        respond(w, head_only, 500, &[], b"");
        return Err(e);
    }
    let mut h = headers.to_vec();
    if !etag.is_empty() {
        h.push(("ETag", etag));
    }
    h.push(("Accept-Ranges", "bytes"));
    let cr = format!("bytes {from}-{}/{len}", (from + n).saturating_sub(1));
    if code == 206 {
        h.push(("Content-Range", &cr));
    }
    write_within(w, head(code, &h, Some(n)).as_bytes(), Instant::now(), pace.time)?;
    if !head_only {
        send_pieces(w, f, n, pace)?;
    }
    w.shutdown(std::net::Shutdown::Write)
}

/// The next `n` bytes of `f`, at `pace`. Not by `io::copy`, which starts the socket's timeout
/// again each time a little has gone: a reader that trickled had 1.9 s of a limit of 1 s (tried
/// 2026-12-20).
fn send_pieces(w: &mut TcpStream, f: &mut std::fs::File, n: u64, pace: Pace) -> io::Result<()> {
    let mut buf = vec![0; PIECE.min(n as usize)];
    let mut left = n;
    while left > 0 {
        let start = Instant::now();
        let mut piece = left.min(pace.bytes.max(1));
        left -= piece;
        while piece > 0 {
            let most = piece.min(PIECE as u64) as usize;
            let got = match f.read(&mut buf[..most]) {
                Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the file was cut short")),
                Ok(got) => got,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            write_within(w, &buf[..got], start, pace.time)?;
            piece -= got as u64;
        }
    }
    Ok(())
}

/// Writes all of `b` before `time` has gone by since `start`, or gives `TimedOut`.
fn write_within(w: &mut TcpStream, mut b: &[u8], start: Instant, time: Duration) -> io::Result<()> {
    let late = || io::Error::new(io::ErrorKind::TimedOut, "the reader fell behind");
    while !b.is_empty() {
        w.set_write_timeout(Some(time_left(start, time).ok_or_else(late)?))?;
        match w.write(b) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => b = &b[n..],
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if timed_out(&e) => return Err(late()),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// A `Range` header's one byte range within `len` bytes: `None` for no range (or one this
/// doesn't read, which gets the whole file), `Some(None)` for one past the end.
fn range(header: &str, len: u64) -> Option<Option<(u64, u64)>> {
    let spec = header.strip_prefix("bytes=")?;
    if spec.contains(',') {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    let r = match (a.parse::<u64>().ok(), b.parse::<u64>().ok()) {
        (Some(a), Some(b)) if a <= b => (a, b.min(len.saturating_sub(1))),
        (Some(a), None) if b.is_empty() => (a, len.saturating_sub(1)),
        (None, Some(n)) if a.is_empty() && n > 0 => (len.saturating_sub(n), len.saturating_sub(1)),
        _ => return None,
    };
    Some((r.0 < len).then_some(r))
}

/// A plain-text error.
pub fn error(w: &mut TcpStream, code: u16, msg: &str, extra: &[(&str, &str)]) {
    let mut h = vec![("Content-Type", "text/plain; charset=utf-8"), ("X-Content-Type-Options", "nosniff")];
    h.extend_from_slice(extra);
    respond(w, false, code, &h, format!("{msg}\n").as_bytes());
}

/// Listens on `addr`: `:8130` is every interface, IPv6 and IPv4.
pub fn listen(addr: &str) -> io::Result<std::net::TcpListener> {
    use std::net::{SocketAddr, TcpListener, ToSocketAddrs};
    if let Some(port) = addr.strip_prefix(':') {
        return TcpListener::bind(format!("[::]:{port}"))
            .or_else(|_| TcpListener::bind(format!("0.0.0.0:{port}")));
    }
    let addrs: Vec<SocketAddr> = addr.to_socket_addrs()?.collect();
    TcpListener::bind(&addrs[..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(host: &str, origin: &str) -> Request {
        let mut headers = vec![("Host".to_string(), host.to_string())];
        if !origin.is_empty() {
            headers.push(("Origin".to_string(), origin.to_string()));
        }
        Request { method: "GET".into(), path: "/ws".into(), query: String::new(), headers, body: Vec::new() }
    }

    #[test]
    fn unescape_decodes_percents_only() {
        assert_eq!(unescape("Rain%20%C3%A9t%C3%A9+x.brr"), "Rain \u{e9}t\u{e9}+x.brr");
        assert_eq!(unescape("50%"), "50%");
        assert_eq!(unescape("%zz%41"), "%zzA");
        assert_eq!(param("a=b+c%2B", "a").as_deref(), Some("b c+"));
    }

    #[test]
    fn same_site_passes_the_page_and_the_lan() {
        for (host, origin) in [
            ("localhost:8080", "http://localhost:8080"),
            ("127.0.0.1:8080", "http://127.0.0.1:8080"),
            ("192.168.1.20:8080", "http://192.168.1.20:8080"),
            ("[::1]:8080", "http://[::1]:8080"),
            ("studio.local:8080", "http://Studio.local:8080"),
            ("studio:8080", "http://studio:8080"),
            ("box.home.arpa", "http://box.home.arpa"),
            ("studio.fritz.box:8080", "http://studio.fritz.box:8080"),
            ("localhost:8080", ""), // not a browser, or a browser's own GET
            ("x", ""),
            ("", ""),
        ] {
            assert!(same_site(&req(host, origin)), "{host} {origin}");
        }
    }

    #[test]
    fn same_site_refuses_other_sites_and_rebinding() {
        for (host, origin) in [
            ("localhost:8080", "http://evil.example"),
            ("localhost:8080", "http://localhost:9090"),
            ("localhost:8080", "null"),
            ("localhost:8080", "https://localhost:8080"),
            ("evil.example:8080", "http://evil.example:8080"), // DNS rebinding
            ("evil.example:8080", ""),
            ("[not-an-address]:8080", ""),
        ] {
            assert!(!same_site(&req(host, origin)), "{host} {origin}");
        }
    }

    #[test]
    fn the_encoding_is_chosen_by_its_q() {
        for (header, want) in [
            ("", None),
            ("br", Some("br")),
            ("gzip, deflate, br, zstd", Some("br")), // a tie: the first offered
            ("gzip", Some("gzip")),
            ("deflate", None),
            ("GZip", Some("gzip")),
            ("br;q=0", None),
            ("br;q=0, gzip", Some("gzip")),
            ("br;q=0.000,gzip;q=0.001", Some("gzip")),
            ("br;q=0.5, gzip;q=0.8", Some("gzip")),
            ("br ; q=0.8 , gzip ; Q=0.5", Some("br")),
            ("*", Some("br")),
            ("*;q=0", None),
            ("br;q=0, *", Some("gzip")),
            ("gzip, *;q=0.1", Some("gzip")),
            ("identity", None),
            ("identity, gzip", Some("gzip")),
            ("identity, gzip;q=0.5", None),
            ("identity;q=0.5, gzip", Some("gzip")),
            ("br;q=no, gzip;q=2", None),
            ("br;q=NaN, gzip;q=-1", None),
            ("brr, xgzip", None),
            (",,;q=1, ;", None),
        ] {
            assert_eq!(encoding(header, &["br", "gzip"]), want, "{header:?}");
        }
        assert_eq!(encoding("br, gzip", &["gzip", "br"]), Some("gzip"));
        assert_eq!(encoding("br, *", &[]), None);
    }

    #[test]
    fn an_etag_is_found_in_a_list() {
        for (header, want) in [
            ("", false),
            ("*", true),
            (" * ", true),
            (r#""a""#, true),
            (r#"W/"a""#, true),
            (r#""b""#, false),
            (r#""aa""#, false),
            (r#""b", "a""#, true),
            (r#""b",W/"a" , "c""#, true),
            (r#", ,"b",,"a""#, true),
            (r#""b,"a""#, false), // the tag is `b,`, and what follows isn't one
            (r#""x,y", "a""#, true),
            (r#""x, "#, false),
            ("a", false),
            (r#"a, "a""#, false),
            (r#"w/"a""#, false),
            (r#"""#, false),
            (r#""b", *"#, false),
            ("\"\u{e9}\", \"a\"", true),
        ] {
            assert_eq!(etag_matches(header, r#""a""#), want, "{header:?}");
            assert_eq!(etag_matches(header, r#"W/"a""#), want, "{header:?}, a weak one here");
        }
        assert!(etag_matches(r#""x,y""#, r#""x,y""#) && !etag_matches(r#""x""#, r#""x,y""#));
    }

    #[test]
    fn ranges() {
        assert_eq!(range("", 100), None);
        assert_eq!(range("bytes=0-", 100), Some(Some((0, 99))));
        assert_eq!(range("bytes=10-19", 100), Some(Some((10, 19))));
        assert_eq!(range("bytes=90-200", 100), Some(Some((90, 99))));
        assert_eq!(range("bytes=-10", 100), Some(Some((90, 99))));
        assert_eq!(range("bytes=100-", 100), Some(None));
        assert_eq!(range("bytes=0-1,5-6", 100), None);
        assert_eq!(range("items=0-1", 100), None);
    }

    /// What `f` answers to `raw`, over a socket of its own, read back to its close.
    fn answer(raw: &str, f: impl FnOnce(&mut TcpStream, &Request)) -> Vec<u8> {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap();
        let raw = raw.to_string();
        let t = std::thread::spawn(move || {
            let mut s = TcpStream::connect(at).unwrap();
            s.write_all(raw.as_bytes()).unwrap();
            let mut got = Vec::new();
            s.read_to_end(&mut got).unwrap();
            got
        });
        let (s, _) = l.accept().unwrap();
        let mut w = s.try_clone().unwrap();
        let req = read_head(&mut BufReader::new(s)).unwrap();
        f(&mut w, &req);
        drop(w);
        t.join().unwrap()
    }

    /// A file served for `raw`, the answer read back whole.
    fn served(path: &std::path::Path, raw: &str) -> Vec<u8> {
        answer(raw, |w, req| file(w, req, path, "audio/wav"))
    }

    // The next three hold every byte of an answer as it was on 2026-12-20, before the work for a
    // public site (`RFC-web-http-sites.md`, step 1): the tools' pages are read by what's here.

    #[test]
    fn respond_keeps_its_bytes() {
        let get = |head_only, code, headers: &[(&str, &str)], body: &[u8]| {
            let got = answer("GET / HTTP/1.1\r\n\r\n", |w, _| respond(w, head_only, code, headers, body));
            String::from_utf8(got).unwrap()
        };
        for (code, reason) in [
            (200, "OK"),
            (206, "Partial Content"),
            (400, "Bad Request"),
            (403, "Forbidden"),
            (404, "Not Found"),
            (405, "Method Not Allowed"),
            (409, "Conflict"),
            (416, "Range Not Satisfiable"),
            (500, "Internal Server Error"),
            (599, "Internal Server Error"), // one it has no words for
        ] {
            assert_eq!(
                get(false, code, &[], b"hi"),
                format!("HTTP/1.1 {code} {reason}\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi")
            );
        }
        // The caller's headers come first, in the order given.
        let headers = [("Content-Type", "text/html"), ("Cache-Control", "no-store")];
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\n\
                    Content-Length: 5\r\nConnection: close\r\n\r\n";
        assert_eq!(get(false, 200, &headers, b"<p>\r\n"), format!("{head}<p>\r\n"));
        // HEAD: the body's length, and no body.
        assert_eq!(get(true, 200, &headers, b"<p>\r\n"), head);
        assert_eq!(
            get(false, 200, &[], b""),
            "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
    }

    #[test]
    fn respond_within_sends_what_respond_does() {
        let long: Vec<u8> = (0..1_000_003u32).map(|k| (k % 253) as u8).collect();
        let headers = [("Content-Type", "text/html"), ("ETag", "\"a\"")];
        for (head_only, code, headers, body) in [
            (false, 200, &headers[..], &b"<p>\r\n"[..]),
            (true, 200, &headers, b"<p>\r\n"),
            (false, 200, &[], b""),
            (false, 404, &headers, b"none"),
            (false, 304, &headers, b"hi"),
            (true, 304, &headers, b""),
            // Round the edges of the piece that goes with the head, and well past it.
            (false, 200, &headers, &long[..PIECE - 1]),
            (false, 200, &headers, &long[..PIECE]),
            (false, 200, &headers, &long[..PIECE + 1]),
            (false, 200, &headers, &long),
            (true, 200, &headers, &long),
        ] {
            let ask = "GET / HTTP/1.1\r\n\r\n";
            let want = answer(ask, |w, _| respond(w, head_only, code, headers, body));
            // Pieces above what goes first, below it, and none at all, which is taken as one byte.
            for bytes in [100_001, 1000, 0] {
                if bytes == 0 && body.len() > 2 * PIECE {
                    continue; // a million writes
                }
                let pace = Pace { bytes, ..EASY };
                let got =
                    answer(ask, |w, _| respond_within(w, head_only, code, headers, body, pace).unwrap());
                assert!(got == want, "{code}, {} bytes by {bytes}", body.len());
            }
        }
    }

    #[test]
    fn respond_has_words_for_a_site() {
        for (code, reason) in [
            (308, "Permanent Redirect"),
            (408, "Request Timeout"),
            (431, "Request Header Fields Too Large"),
            (503, "Service Unavailable"),
        ] {
            let got = answer("GET / HTTP/1.1\r\n\r\n", |w, _| respond(w, false, code, &[], b"hi"));
            assert_eq!(
                String::from_utf8(got).unwrap(),
                format!("HTTP/1.1 {code} {reason}\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi")
            );
        }
        // A 304 has no body and no length, for GET and HEAD, even handed a body.
        for (head_only, body) in [(false, &b""[..]), (true, b""), (false, b"hi"), (true, b"hi")] {
            let got = answer("GET / HTTP/1.1\r\n\r\n", |w, _| {
                respond(w, head_only, 304, &[("ETag", "\"a\"")], body);
            });
            assert_eq!(
                String::from_utf8(got).unwrap(),
                "HTTP/1.1 304 Not Modified\r\nETag: \"a\"\r\nConnection: close\r\n\r\n"
            );
        }
    }

    #[test]
    fn error_keeps_its_bytes() {
        let got = answer("GET / HTTP/1.1\r\n\r\n", |w, _| error(w, 404, "not found", &[]));
        assert_eq!(
            String::from_utf8(got).unwrap(),
            "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain; charset=utf-8\r\n\
             X-Content-Type-Options: nosniff\r\nContent-Length: 10\r\nConnection: close\r\n\r\nnot found\n"
        );
        let got = answer("PUT / HTTP/1.1\r\n\r\n", |w, _| {
            error(w, 405, "Method Not Allowed", &[("Allow", "GET, HEAD")]);
        });
        assert_eq!(
            String::from_utf8(got).unwrap(),
            "HTTP/1.1 405 Method Not Allowed\r\nContent-Type: text/plain; charset=utf-8\r\n\
             X-Content-Type-Options: nosniff\r\nAllow: GET, HEAD\r\nContent-Length: 19\r\n\
             Connection: close\r\n\r\nMethod Not Allowed\n"
        );
    }

    #[test]
    fn file_keeps_its_bytes() {
        let dir = Folder::new("bytes");
        let (ten, empty) = (dir.0.join("ten.wav"), dir.0.join("empty.wav"));
        std::fs::write(&ten, b"0123456789").unwrap();
        std::fs::write(&empty, b"").unwrap();
        let get = |path: &std::path::Path, method: &str, range: &str| {
            let range = if range.is_empty() { String::new() } else { format!("Range: {range}\r\n") };
            String::from_utf8(served(path, &format!("{method} /x HTTP/1.1\r\n{range}\r\n"))).unwrap()
        };
        let whole = |n: usize, body: &str| {
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nAccept-Ranges: bytes\r\n\
                 Cache-Control: no-cache\r\nContent-Length: {n}\r\nConnection: close\r\n\r\n{body}"
            )
        };
        let part = |at: &str, n: usize, body: &str| {
            format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/wav\r\nAccept-Ranges: bytes\r\n\
                 Cache-Control: no-cache\r\nContent-Range: bytes {at}/10\r\nContent-Length: {n}\r\n\
                 Connection: close\r\n\r\n{body}"
            )
        };
        let refused = |code: &str, extra: &str, words: &str| {
            format!(
                "HTTP/1.1 {code}\r\nContent-Type: text/plain; charset=utf-8\r\n\
                 X-Content-Type-Options: nosniff\r\n{extra}Content-Length: {}\r\n\
                 Connection: close\r\n\r\n{words}\n",
                words.len() + 1
            )
        };
        let past = |len: usize| {
            let extra = format!("Content-Range: bytes */{len}\r\n");
            refused("416 Range Not Satisfiable", &extra, "no such range")
        };

        assert_eq!(get(&ten, "GET", ""), whole(10, "0123456789"));
        assert_eq!(get(&ten, "HEAD", ""), whole(10, ""));
        assert_eq!(get(&empty, "GET", ""), whole(0, ""));
        // One range: within, at either end, and running past the end.
        assert_eq!(get(&ten, "GET", "bytes=2-4"), part("2-4", 3, "234"));
        assert_eq!(get(&ten, "GET", "bytes=0-0"), part("0-0", 1, "0"));
        assert_eq!(get(&ten, "GET", "bytes=0-"), part("0-9", 10, "0123456789"));
        assert_eq!(get(&ten, "GET", "bytes=9-"), part("9-9", 1, "9"));
        assert_eq!(get(&ten, "GET", "bytes=-3"), part("7-9", 3, "789"));
        assert_eq!(get(&ten, "GET", "bytes=-30"), part("0-9", 10, "0123456789"));
        assert_eq!(get(&ten, "GET", "bytes=8-30"), part("8-9", 2, "89"));
        assert_eq!(get(&ten, "HEAD", "bytes=2-4"), part("2-4", 3, ""));
        // A range it doesn't read gets the whole file.
        for range in ["bytes=0-1,5-6", "bytes=4-2", "bytes=-0", "bytes=x-", "items=0-1"] {
            assert_eq!(get(&ten, "GET", range), whole(10, "0123456789"), "{range}");
        }
        // Past the end, and a file that isn't there. HEAD gets the words too, as it's always had.
        assert_eq!(get(&ten, "GET", "bytes=10-"), past(10));
        assert_eq!(get(&ten, "HEAD", "bytes=10-"), past(10));
        assert_eq!(get(&empty, "GET", "bytes=0-"), past(0));
        let none = refused("404 Not Found", "", "not found");
        assert_eq!(get(&dir.0.join("none.wav"), "GET", ""), none);
        assert_eq!(get(&dir.0.join("none.wav"), "HEAD", ""), none);
    }

    #[test]
    fn a_file_is_sent_whole_or_its_range_a_piece_at_a_time() {
        let dir = std::env::temp_dir().join(format!("as-http-file-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("long.wav");
        // Bigger than io::copy's piece, many times over.
        let body: Vec<u8> = (0..1_000_003u32).map(|k| (k % 253) as u8).collect();
        std::fs::write(&path, &body).unwrap();
        let split = |got: &[u8]| {
            let at = got.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
            (String::from_utf8_lossy(&got[..at]).into_owned(), got[at + 4..].to_vec())
        };
        let (head, got) = split(&served(&path, "GET /x HTTP/1.1\r\nHost: x\r\n\r\n"));
        assert!(head.starts_with("HTTP/1.1 200 OK") && head.contains("Content-Length: 1000003"), "{head}");
        assert!(got == body);
        let (head, got) = split(&served(&path, "GET /x HTTP/1.1\r\nHost: x\r\nRange: bytes=10-19\r\n\r\n"));
        assert!(
            head.starts_with("HTTP/1.1 206") && head.contains("Content-Range: bytes 10-19/1000003"),
            "{head}"
        );
        assert_eq!(got, body[10..20]);
        let (head, got) = split(&served(&path, "HEAD /x HTTP/1.1\r\nHost: x\r\n\r\n"));
        assert!(head.contains("Content-Length: 1000003") && got.is_empty(), "{head}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A head read within `limits` while `client` writes it, how long that took, and the socket.
    fn headed(
        limits: Limits,
        client: impl FnOnce(&mut TcpStream) + Send + 'static,
    ) -> (Result<Request, HeadError>, Duration, BufReader<TcpStream>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap();
        std::thread::spawn(move || client(&mut TcpStream::connect(at).unwrap()));
        let mut r = BufReader::new(l.accept().unwrap().0);
        let t = Instant::now();
        let got = read_head_within(&mut r, limits);
        (got, t.elapsed(), r)
    }

    /// Writes `pieces` one at a time, `gap` apart, until the other end has gone.
    fn drip(s: &mut TcpStream, pieces: impl Iterator<Item = Vec<u8>>, gap: Duration) {
        for p in pieces {
            if s.write_all(&p).is_err() {
                return;
            }
            std::thread::sleep(gap);
        }
    }

    const MS: Duration = Duration::from_millis(1);
    /// Limits no head here comes near.
    const WIDE: Limits = Limits { bytes: 1 << 20, time: Duration::from_secs(20) };

    #[test]
    fn a_head_is_read_within_its_limits() {
        // In two pieces, split within a line, with the body's first bytes behind it.
        let (got, _, mut r) = headed(WIDE, |s| {
            s.write_all(b"POST /a?b=c HTTP/1.1\r\nHo").unwrap();
            std::thread::sleep(20 * MS);
            s.write_all(b"st: x\r\nContent-Length: 2\r\n\r\nhi").unwrap();
        });
        let mut req = got.unwrap();
        assert_eq!((&*req.method, &*req.path, &*req.query, req.header("host")), ("POST", "/a", "b=c", "x"));
        assert_eq!(r.get_ref().read_timeout().unwrap(), Some(Duration::from_secs(5)));
        read_body(&mut r, &mut req, 10).unwrap();
        assert_eq!(req.body, b"hi");
    }

    #[test]
    fn a_dripped_head_runs_out_of_time() {
        // Each piece comes well within the limit; the whole would take ten times it.
        let limits = Limits { time: 200 * MS, ..WIDE };
        let within = |s: &mut TcpStream| {
            s.write_all(b"GET / HTTP/1.1\r\nX: ").unwrap();
            drip(s, (0..100).map(|_| b"a".to_vec()), 20 * MS);
        };
        let between = |s: &mut TcpStream| {
            s.write_all(b"GET / HTTP/1.1\r\n").unwrap();
            drip(s, (0..100).map(|k| format!("X-{k}: a\r\n").into_bytes()), 20 * MS);
        };
        for (got, took, r) in [headed(limits, within), headed(limits, between)] {
            assert!(matches!(got, Err(HeadError::TooSlow)), "{:?}", got.err());
            assert!(took >= 190 * MS && took < 1500 * MS, "{took:?}");
            assert_eq!(r.get_ref().read_timeout().unwrap(), Some(Duration::from_secs(5)));
        }
    }

    #[test]
    fn a_head_too_long_is_told_from_one_that_fits() {
        let head = |n: usize| {
            let mut h = b"GET / HTTP/1.1\r\nX: ".to_vec();
            h.resize(n - 4, b'a');
            h.extend_from_slice(b"\r\n\r\n");
            h
        };
        let limits = Limits { bytes: 16 << 10, ..WIDE };
        // The very most, with a body behind it that doesn't count.
        let mut most = head(16 << 10);
        most.extend_from_slice(&[b'b'; 5000]);
        assert!(headed(limits, move |s| s.write_all(&most).unwrap()).0.is_ok());
        // One more, and a line that never ends.
        for raw in [head((16 << 10) + 1), vec![b'a'; 40_000]] {
            let (got, _, _) = headed(limits, move |s| {
                let _ = s.write_all(&raw);
            });
            assert!(matches!(got, Err(HeadError::TooLong)), "{:?}", got.err());
        }
    }

    #[test]
    fn a_head_that_is_no_request_says_why() {
        for (raw, why) in [
            (&b"GET /\r\n\r\n"[..], "bad request line"),
            (b"\r\n", "bad request line"),
            (b"GET / HTTP/2\r\n\r\n", "not HTTP/1"),
            (b"GET / HTTP/1.1\r\nnone\r\n\r\n", "bad header"),
            (b"GET / HTTP/1.1\r\nX: \xff\r\n\r\n", "bad request"),
            (b"GET / HTTP/1.1\r\nX: cut", "bad request"),
        ] {
            let (got, _, _) = headed(WIDE, move |s| s.write_all(raw).unwrap());
            assert!(matches!(got, Err(HeadError::Malformed(w)) if w == why), "{why}: {:?}", got.err());
        }
        // Nothing at all: closed at once, or open and silent.
        let (got, _, _) = headed(WIDE, |_| ());
        assert!(matches!(got, Err(HeadError::Nothing)), "{:?}", got.err());
        let (got, _, _) = headed(Limits { time: 50 * MS, ..WIDE }, |s| {
            let _ = s.read(&mut [0]);
        });
        assert!(matches!(got, Err(HeadError::Nothing)), "{:?}", got.err());
    }

    /// A folder of this test's own, removed when it's done with.
    struct Folder(std::path::PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!("web-http-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Folder(dir)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const EASY: Pace = Pace { bytes: 128 << 10, time: Duration::from_secs(20) };

    #[test]
    fn send_file_sends_the_callers_headers_and_the_range_asked_for() {
        let dir = Folder::new("send");
        let (ten, empty) = (dir.0.join("ten"), dir.0.join("empty"));
        std::fs::write(&ten, b"0123456789").unwrap();
        std::fs::write(&empty, b"").unwrap();
        let get = |path: &std::path::Path, etag: &str, asked: &str| {
            let (method, lines) = asked.split_once(' ').unwrap_or((asked, ""));
            let lines: String =
                lines.split('|').filter(|l| !l.is_empty()).map(|l| format!("{l}\r\n")).collect();
            let got = answer(&format!("{method} /x HTTP/1.1\r\n{lines}\r\n"), |w, req| {
                let mut f = std::fs::File::open(path).unwrap();
                // Where the file was read to doesn't matter.
                io::Seek::seek(&mut f, io::SeekFrom::Start(4)).unwrap();
                let headers = [("Content-Type", "audio/mpeg"), ("Cache-Control", "max-age=86400")];
                send_file(w, req, &mut f, &headers, etag, EASY).unwrap();
            });
            String::from_utf8(got).unwrap()
        };
        let whole = |n: usize, body: &str| {
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nCache-Control: max-age=86400\r\n\
                 ETag: \"a\"\r\nAccept-Ranges: bytes\r\nContent-Length: {n}\r\nConnection: close\r\n\r\n{body}"
            )
        };
        let part = |at: &str, body: &str| {
            format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/mpeg\r\nCache-Control: max-age=86400\r\n\
                 ETag: \"a\"\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {at}/10\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
        };
        let a = r#""a""#;
        let all = whole(10, "0123456789");
        assert_eq!(get(&ten, a, "GET"), all);
        assert_eq!(get(&ten, a, "HEAD"), whole(10, ""));
        assert_eq!(get(&empty, a, "GET"), whole(0, ""));
        assert_eq!(get(&ten, "", "GET"), all.replace("ETag: \"a\"\r\n", ""));
        // Ranges at both ends, and past the end.
        assert_eq!(get(&ten, a, "GET Range: bytes=0-0"), part("0-0", "0"));
        assert_eq!(get(&ten, a, "GET Range: bytes=9-"), part("9-9", "9"));
        assert_eq!(get(&ten, a, "GET Range: bytes=-3"), part("7-9", "789"));
        assert_eq!(get(&ten, a, "GET Range: bytes=8-30"), part("8-9", "89"));
        let past = get(&ten, a, "GET Range: bytes=10-");
        assert!(past.starts_with("HTTP/1.1 416 Range Not Satisfiable\r\n"), "{past}");
        assert!(past.contains("\r\nContent-Range: bytes */10\r\n") && !past.contains("max-age"), "{past}");
        // HEAD has GET's headers, whatever range it names.
        assert_eq!(get(&ten, a, "HEAD Range: bytes=2-4"), whole(10, ""));
        assert_eq!(get(&ten, a, "HEAD Range: bytes=10-"), whole(10, ""));
        // If-Range: this very tag, and a strong one. Anything else gets the whole file.
        assert_eq!(get(&ten, a, "GET Range: bytes=2-4|If-Range: \"a\""), part("2-4", "234"));
        for stale in ["\"b\"", "W/\"a\"", "a", "\"b\", \"a\"", "*", "Sun, 20 Dec 2026 00:00:00 GMT"] {
            assert_eq!(get(&ten, a, &format!("GET Range: bytes=2-4|If-Range: {stale}")), all, "{stale}");
            assert_eq!(get(&ten, a, &format!("GET Range: bytes=10-|If-Range: {stale}")), all, "{stale}");
        }
        let weak = get(&ten, "W/\"a\"", "GET Range: bytes=2-4|If-Range: W/\"a\"");
        assert_eq!(weak, all.replace("ETag: ", "ETag: W/"));
    }

    #[test]
    fn send_file_sends_many_pieces_in_order() {
        let dir = Folder::new("pieces");
        let path = dir.0.join("long");
        let body: Vec<u8> = (0..1_000_003u32).map(|k| (k % 253) as u8).collect();
        std::fs::write(&path, &body).unwrap();
        // Pieces above what's held at once, below it, and none at all, which is taken as one byte.
        for (bytes, from) in [(100_001, 0), (1000, 17), (0, 999_000)] {
            let got = answer(&format!("GET / HTTP/1.1\r\nRange: bytes={from}-\r\n\r\n"), |w, req| {
                let mut f = std::fs::File::open(&path).unwrap();
                send_file(w, req, &mut f, &[], "", Pace { bytes, ..EASY }).unwrap();
            });
            let at = got.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
            assert!(got[at..] == body[from..], "{bytes}");
        }
        // A file shorter than it was said to be is an error, and what there is has gone.
        let got = answer("GET / HTTP/1.1\r\n\r\n", |w, _| {
            let e = send_pieces(w, &mut std::fs::File::open(&path).unwrap(), 1_000_004, EASY).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::UnexpectedEof);
        });
        assert!(got == body);
    }

    /// 64 MiB sent at `pace` to a reader that is `client`: how it ended, and how long it took.
    /// More than a socket's buffers hold, so the reader sets the speed.
    fn paced(
        name: &str,
        pace: Pace,
        client: impl FnOnce(&mut TcpStream) + Send + 'static,
    ) -> (io::Result<()>, Duration) {
        let dir = Folder::new(name);
        let path = dir.0.join("big");
        std::fs::File::create(&path).unwrap().set_len(64 << 20).unwrap();
        let req = Request { headers: Vec::new(), ..req("x", "") };
        against(client, |w| send_file(w, &req, &mut std::fs::File::open(&path).unwrap(), &[], "", pace))
    }

    /// As [`paced`], from memory.
    fn paced_from_memory(
        pace: Pace,
        client: impl FnOnce(&mut TcpStream) + Send + 'static,
    ) -> (io::Result<()>, Duration) {
        let body = vec![0; 64 << 20];
        against(client, |w| respond_within(w, false, 200, &[], &body, pace))
    }

    /// How `send` to a `client` ended, and how long it took.
    fn against(
        client: impl FnOnce(&mut TcpStream) + Send + 'static,
        send: impl FnOnce(&mut TcpStream) -> io::Result<()>,
    ) -> (io::Result<()>, Duration) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap();
        let t = std::thread::spawn(move || client(&mut TcpStream::connect(at).unwrap()));
        let mut w = l.accept().unwrap().0;
        let start = Instant::now();
        let got = send(&mut w);
        let took = start.elapsed();
        drop(w);
        t.join().unwrap();
        (got, took)
    }

    /// Reads `n` bytes every 10 ms, until there are no more.
    fn sip(s: &mut TcpStream, n: usize) {
        let mut b = vec![0; n];
        while s.read_exact(&mut b).is_ok() {
            std::thread::sleep(10 * MS);
        }
    }

    #[test]
    fn a_reader_that_stalls_or_trickles_is_dropped() {
        let dropped = |(got, took): (io::Result<()>, Duration), most: Duration| {
            assert_eq!(got.unwrap_err().kind(), io::ErrorKind::TimedOut);
            assert!(took >= 290 * MS && took < most, "{took:?}");
        };
        // One that reads nothing.
        let pace = Pace { bytes: 128 << 10, time: 300 * MS };
        dropped(paced("stall", pace, |_| std::thread::sleep(1500 * MS)), 1400 * MS);
        dropped(paced_from_memory(pace, |_| std::thread::sleep(1500 * MS)), 1400 * MS);
        // One that always takes a little, and would take 10 s over the piece.
        let pace = Pace { bytes: 64 << 20, time: 300 * MS };
        dropped(paced("trickle", pace, |s| sip(s, 64 << 10)), 2000 * MS);
        dropped(paced_from_memory(pace, |s| sip(s, 64 << 10)), 2000 * MS);
    }

    #[test]
    fn a_slow_reader_is_waited_for() {
        // The whole takes longer than a piece may.
        let pace = Pace { bytes: 1 << 20, time: 1000 * MS };
        for (got, took) in
            [paced("slow", pace, |s| sip(s, 256 << 10)), paced_from_memory(pace, |s| sip(s, 256 << 10))]
        {
            got.unwrap();
            assert!(took > 1500 * MS, "{took:?}");
        }
    }

    /// What `read_head` makes of what `client` writes, and how long it took.
    fn plain_head(client: impl FnOnce(&mut TcpStream) + Send + 'static) -> (io::Result<Request>, Duration) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap();
        std::thread::spawn(move || client(&mut TcpStream::connect(at).unwrap()));
        let mut r = BufReader::new(l.accept().unwrap().0);
        let t = Instant::now();
        (read_head(&mut r), t.elapsed())
    }

    #[test]
    fn read_head_takes_a_mebibyte_and_no_more() {
        for (n, fits) in [(1 << 20, true), ((1 << 20) + 1, false)] {
            let (got, _) = plain_head(move |s| {
                let mut h = b"GET / HTTP/1.1\r\nX: ".to_vec();
                h.resize(n - 4, b'a');
                h.extend_from_slice(b"\r\n\r\n");
                let _ = s.write_all(&h);
            });
            assert_eq!(
                got.as_ref().map(|_| ()).map_err(io::Error::kind),
                if fits { Ok(()) } else { Err(io::ErrorKind::InvalidData) }
            );
        }
    }

    /// Slow: it waits out the 5 s. A head dripped over 21 s was answered before 2026-12-20.
    #[test]
    fn read_head_gives_a_whole_head_five_seconds() {
        if std::env::var_os("FAMILY_SLOW").is_none() {
            eprintln!("skipped: slow, set FAMILY_SLOW=1 to run it");
            return;
        }
        let (got, took) = plain_head(|s| {
            s.write_all(b"GET / HTTP/1.1\r\nX: ").unwrap();
            drip(s, (0..20).map(|_| b"a".to_vec()), 500 * MS);
        });
        assert_eq!(got.err().map(|e| e.kind()), Some(io::ErrorKind::TimedOut));
        assert!(took >= 4900 * MS && took < 8000 * MS, "{took:?}");
    }

    /// A request written to a socket of its own, read back by `read_head` and `copy_body`.
    fn sent(raw: Vec<u8>) -> (Request, io::Result<Vec<u8>>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap();
        let t = std::thread::spawn(move || {
            let mut s = TcpStream::connect(at).unwrap();
            s.write_all(&raw).unwrap();
        });
        let (s, _) = l.accept().unwrap();
        let mut r = BufReader::new(s);
        let req = read_head(&mut r).unwrap();
        let mut body = Vec::new();
        let got = copy_body(&mut r, &req, &mut body).map(|_| body);
        t.join().unwrap();
        (req, got)
    }

    #[test]
    fn a_body_bigger_than_kept_is_streamed_whole() {
        let body: Vec<u8> = (0..3 * MAX_BODY).map(|k| (k % 251) as u8).collect();
        let mut raw =
            format!("PUT /upload?kind=sounds HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n", body.len())
                .into_bytes();
        raw.extend_from_slice(&body);
        let (req, got) = sent(raw);
        assert_eq!(
            (req.method.as_str(), req.path.as_str(), req.query.as_str()),
            ("PUT", "/upload", "kind=sounds")
        );
        assert_eq!(got.unwrap(), body);
        // Short of its length: the sender gave up.
        let (_, got) = sent(b"PUT /u HTTP/1.1\r\nContent-Length: 10\r\n\r\nabc".to_vec());
        assert_eq!(got.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }

    /// A request written to a socket of its own, its head read, then its body up to `max`.
    fn kept(raw: &'static [u8], max: usize) -> Request {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap();
        let t = std::thread::spawn(move || {
            let mut s = TcpStream::connect(at).unwrap();
            s.write_all(raw).unwrap();
            s // held open: a body short of its length would be waited for, not cut
        });
        let (s, _) = l.accept().unwrap();
        let mut r = BufReader::new(s);
        let mut req = read_head(&mut r).unwrap();
        assert!(req.body.is_empty(), "read_head leaves the body");
        read_body(&mut r, &mut req, max).unwrap();
        drop(t.join().unwrap());
        req
    }

    #[test]
    fn a_body_is_kept_up_to_its_cap() {
        let cmd = b"POST /cmd HTTP/1.1\r\nContent-Length: 10\r\n\r\n0123456789";
        assert_eq!(kept(cmd, 4).body, b"0123");
        assert_eq!(kept(cmd, 4096).body, b"0123456789");
        // No Content-Length, no body: nothing is waited for.
        let get = kept(b"GET /none HTTP/1.1\r\nHost: x\r\n\r\n", 4096);
        assert!(get.path == "/none" && get.body.is_empty());
    }

    #[test]
    fn same_site_knows_this_machine_by_name() {
        let me = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap();
        let host = format!("{}.example.org:8080", me.trim());
        assert!(same_site(&req(&host, &format!("http://{host}"))), "{host}");
    }
}
