# Conformance scripts

The engine protocol, version 5 (`docs/engine-protocol.md`, as the others here, is Dexter's), request by request. Each script runs
against a fresh engine started as `--sim` with its defaults: 24 tracks at 48 kHz, takes in
memory, and the demo (take 1 of 5172480 frames with 8 marks, take 2 of 2880000, an empty take
3; take 1 loaded, tracks 1–4 armed), and a simulated 18i20's own controls in memory
(`interface.dx`). The language is described in
`../src/script.rs`.

The scripts in `winding/` run against an engine whose jumps wind (`docs/locate.md`), started with
`--locate 2,8` besides; those in `reel/` against one whose reels are a minute long (`docs/reel.md`),
with `--reel 1`.

`{client}` in a script is the engine's JACK client: `dexter`, or another by `--client` or `script::parse_for`. So `mixes.dx`
holds an engine of any name (Warren, 2026-12-31).
