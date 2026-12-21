# RFC: web-http for a public site

2026-12-20. From egzz's session, at Warren's asking. egzz (`../office-family/egzz`) is a server for
finished websites, and this is milestone 1 of its `BRIEF-egzz.md`: what `web-http` needs before a
site can stand on it. **Warren agreed to this plan 2026-12-20.** Where it stands is in `PLAN.md`. Read against
`4783a2a`.

**The aim:** `web-http` can serve a public site safely, and every tool now on it keeps working. No new
crate, and no new dependency. `web-serve` isn't changed, and egzz doesn't use it.

## Steps, a commit each

1. **Hold what's there.** Tests that keep today's exact bytes from `respond`, `error` and `file`,
   before anything changes.
2. **Reasons.** Add 304, 308, 408, 431 and 503, which all say "Internal Server Error" now. A 304 goes
   out with no body and no `Content-Length`.
3. **A head within limits.** `read_head_within(r, limits)` takes a most in bytes and a time for the
   whole head. egzz wants 16 KiB and 5 s. Its error is a type that says too long, too slow or
   malformed, so the caller can answer 431, 408 or 400, and keeps the system's own error apart.
   - The time left is worked out before each read of the socket, not each line: a line dripped a byte
     at a time has to run out too.
   - Afterwards the socket's read timeout is 5 s, as `read_head` leaves it now.
4. **Fix `read_head` with it, for every tool.** Still 1 MiB, but its 5 s covers the whole head, as its
   comment says. Today it's 5 s a read: a head dripped over 21 s was answered (tried 2026-12-20).
5. **Two header readers.**
   - `encoding(header, offered)` picks from `Accept-Encoding` by its `q` values, the caller's order
     settling a tie. `br;q=0` is a no.
   - `etag_matches(header, etag)` reads `If-None-Match` as a list, weak tags and `*` included.
6. **`send_file`.** Sends an open file with the caller's headers and ETag, `Range`, `If-Range` and
   `HEAD`, in pieces that each have a time limit. egzz wants 128 KiB in 120 s, and no limit on the
   whole. `If-Range` matches a strong tag only; anything else gets the whole file. `file` keeps its
   name, its headers and its bytes.
7. **Papers.** `CHANGES.md` (only step 4 changes what a tool sees), the README's line, and the crate's
   first comment.

The names are Claude's, to be bettered.

## Try first

**The time limit on a piece.** `io::copy` may start the socket's timeout afresh each time a little is
sent, so a trickling reader could outlast it. Test with one before building step 6. If it does, use a
plain read and write loop that checks the clock. `io::copy` is wanted otherwise: with it, 2,000
listeners took 48 MB in all.

**Tried 2026-12-20: it does.** With a limit of 1 s, a trickling reader had 1.9 s of a 128 KiB piece
from `io::copy`, and 1.0 s from a plain write. So `send_file` reads and writes 16 KiB at a time,
which each listener holds: about 32 MB for 2,000, on top of the 48. To be measured again in egzz's
milestone 6.

## Settled while building (2026-12-20)

Claude's, for Warren to correct.

- **`HeadError` has a fourth answer, `Nothing`:** not a byte came. A browser's spare connection is
  closed with nothing said, as `web-serve` does since today, and not answered 408.
- **`send_file` gives `HEAD` no range,** and no body with an error: HTTP has ranges for `GET` alone.
  `file` still answers a `HEAD` with 206, and its 404 and 416 with their words, as it always has.
- **Its 416 leaves out the caller's headers,** which are the file's.

- **`respond_within`, added after the seven steps,** when egzz served pages (its milestone 3): 200
  readers stalled on a 2 MiB picture took it from 5 MiB to 409, since `respond` copies the body for
  each. The new one sends the same bytes from where they are, at a `Pace`. `respond` is as it was.

## Not here

- **The cap on a socket's send buffer.** It needs `libc`, which egzz has and `web-http` doesn't, so
  egzz sets it.
- **Connections kept open for a second request.** One each, then closed, as now.
- **Types, caching rules, limits on connections:** egzz's.

## Done when

- Tests cover a dripped head, within a line and between lines; a head too long; `br;q=0`; a weak
  ETag; a stale `If-Range`; ranges at both ends and past the end; and a reader that stalls. The times
  are short under test.
- fmt, clippy and tests pass here, then `family.sh check libs` in **both** families, with any
  `Cargo.lock` it rewrote put back.
- `libs` is pushed. No tool's pin moves: each gets step 4 when its own pin does.

## Before starting

Run `../dexter-family/family.sh status`, and ask Warren whether another session has `libs` open.
