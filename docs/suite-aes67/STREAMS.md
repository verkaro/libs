# Adding and dropping a network stream while PipeWire runs

2026-12-13, at Warren's asking. PipeWire 1.4.2 (Debian trixie). Read from its manual pages, then
run on a private server: no sound card, no WirePlumber, loopback only, synthetic tones, sender
and receiver on one machine. **Not tried:** a real network, two machines, PTP, a sound card,
WirePlumber, real-time priority, any other version, or a program of our own holding the
receivers (`pw-cli` stood in).

**Yes, it can be done without restarting PipeWire.** Not by asking the running server: a module
can't be loaded into another process (`pw-cli(1)`). A separate program loads the receiver
(`libpipewire-module-rtp-source`, or `-rtp-sap`), and its ports appear in the server's graph.

## The ways

| Way | Adds live | Drops live |
|---|---|---|
| One program holding one `rtp-source` for each stream | yes | yes, by unloading it (see the crash below) |
| `pipewire -c receiver.conf`, a process for each stream | yes | yes, by ending it |
| `rtp-sap` with a rule, making receivers from announcements | yes | when the sender stops announcing, or by unloading it (see below) |

No way was found to change the rules of a loaded `rtp-sap`. `pipewire-pulse` also has a
`module-rtp-recv`; its page lists no way to choose a stream by name. Not tried.

## What was run

- **The others aren't disturbed.** One stream was recorded for 28.5 s while another was added
  and dropped five times by one program, once by a second program and once by
  `pipewire -c`. The recording had no break, and `pw-link -l` was the same before and after. The
  check (each sample against the two before it, for a sine) finds one sample removed on purpose.
- **A JACK client sees them.** `jack_lsp` listed the ports, and `jack_evmon` heard them come and
  go.
- **bay** (under PipeWire's JACK library) listed the streams, linked one, saved the patch, and
  restored the link with `bay load` after the stream was dropped and taken again. A stream taken
  again comes back with no links.
- **SAP:** a rule for one of two announced streams made only that one. A listener started after
  the announcements had it within about 4 s (one run). A sender dropping its stream took the
  receiver away within 5 s.

## Catches

- **The streams live as long as the program that loaded them.** When it ends, they go. A
  patchbay that quits would take them with it.
- **After unloading its only `rtp-sap`, a program loads nothing more.** It stayed up and the
  stream went, but an `rtp-source` loaded next made no ports (3 of 3). `rtp-source` unloads and
  loads again cleanly (3 of 3), and with two `rtp-sap` loaded, unloading either left the other's
  stream (3 of 3). Once, in an earlier run, the program was gone after such an unload; not seen
  again. So hold each stream as its own `rtp-source`.
- **Name each receiver,** and give it a name nothing else has. Without `node.description`, JACK
  names its ports after the machine; two nodes of one name got a number added under JACK. With a
  name of its own, a stream kept it across a drop and a retake.
- **`rtp-sap` receivers' ports were `AUX1` and `AUX2`,** though the sender's were `FL` and `FR`.
- **A 1 ms sender needs a small buffer.** With the graph held at 1024 samples, `rtp-sink` with
  `sess.max-ptime = 1` overran all the time. At 256 it was clean. (Left to itself the graph ran
  lower, apparently at 32, and this test server couldn't keep up: it had no real-time
  priority.)
