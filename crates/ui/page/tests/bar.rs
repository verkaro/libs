//! The command bar in a browser, on two pages: one on the whole kit, as BRR's is, and one with a
//! `C`, a `ctx`, a `hit` and a list of its own, which loads the bar alone, as Dexter's is to. The
//! same is done on both, and the bars drawn come out the same: every use of it, then the table its
//! `line` and the panel's are held to (`testdata/bar-line.txt`), then a text box that does the typing. Only with `SUITE_PAGE_TEST=1`:
//! Falkon offscreen (`browser`). `BAR_SHOTS=DIR` keeps the screenshots, to look at.

mod browser;

use browser::{asked, eval, json, run};
use std::path::PathBuf;

const TABLE: &str = include_str!("../testdata/bar-line.txt");

/// The page on the kit.
const KIT: &str = r##"
kitCanvas(document.getElementById("c"));
setSkin("dark");
const page = { clear: () => { HITS.length = 0; }, taps: () => HITS };
"##;

/// The page with its own way of drawing: its `hit` asks whether a point is in a box, `key` isn't
/// the kit's, the list is made anew each draw, and the context comes after the bar is told.
const OWN: &str = r##"
const C = {};
let S = { hits: [] };
function hit(r, x, y) { return x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h; }
function rrect(r, radius, fill, stroke) {
  ctx.beginPath(); ctx.roundRect(r.x + 0.5, r.y + 0.5, r.w - 1, r.h - 1, radius);
  if (fill) { ctx.fillStyle = fill; ctx.fill(); }
  if (stroke) { ctx.strokeStyle = stroke; ctx.lineWidth = 1; ctx.stroke(); }
}
function text(str, x, y, font, color, align) {
  ctx.font = font; ctx.fillStyle = color; ctx.textAlign = align || "left"; ctx.textBaseline = "middle";
  ctx.fillText(str, x, y);
}
function tapped(rect, id) { S.hits.push({ rect, id }); }
function barKey(r, label, id, o) {
  rrect(r, 3, C.btn, C.btnEdge);
  text(label, r.x + r.w / 2, r.y + r.h / 2 + 0.5, "700 10px sans-serif", C.text, "center");
  tapped(r, id);
  Object.assign(S.hits[S.hits.length - 1], { name: label.toLowerCase(), section: (o || {}).section, disabled: false, bar: (o || {}).bar !== false });
}
kitBar.on({ ctx: () => ctx, C, rrect, text, key: barKey, hit: tapped, hits: () => S.hits });
Object.assign(C, COLOURS);
const ctx = document.getElementById("c").getContext("2d");
const page = { clear: () => { S.hits = []; }, taps: () => S.hits };
"##;

/// What's done on both. `bar()` gives how many checks held and what's wrong, and a number for
/// everything drawn.
const RUN: &str = r##"
const canvas = document.getElementById("c"), FOOT = { x: 0, y: 0, w: 900, h: 26 };
let held = 0, sum = 0;
const wrong = [], did = [];
function is(what, got, want) {
  held++;
  if (JSON.stringify(got) !== JSON.stringify(want)) wrong.push(what + ": " + JSON.stringify(got) + ", not " + JSON.stringify(want));
}
// Draws it, adds the picture to the sum, and gives the ids that can be tapped.
function draw() {
  page.clear();
  const g = canvas.getContext("2d");
  g.fillStyle = C.bg; g.fillRect(0, 0, canvas.width, canvas.height);
  kitBar.draw(FOOT, ": what this screen does");
  for (const v of g.getImageData(0, 0, canvas.width, canvas.height).data) sum = (sum * 31 + v) >>> 0;
  return page.taps().map((h) => h.id);
}
function has(color) {
  const n = parseInt(color.slice(1, 7), 16), d = canvas.getContext("2d").getImageData(4, 4, 892, 18).data;
  for (let i = 0; i < d.length; i += 4) if (d[i] === n >> 16 && d[i + 1] === ((n >> 8) & 255) && d[i + 2] === (n & 255)) return true;
  return false;
}
function press(...keys) { return keys.map((key) => kitBar.key({ key })); }
function options() {
  return [
    { name: "play", act: () => did.push("play") },
    { name: "export", faint: true, act: () => did.push("export") },
    { name: "takes", level: () => [{ name: "trash", ask: "trash take 3?", act: () => did.push("trash") }, { name: "tag", act: () => did.push("tag") }] },
  ];
}
function bar() {
  is("closed, nothing to tap", draw(), []);
  is("closed, it takes nothing", press("y"), [false]);
  kitBar.ask("revert?", () => did.push("revert"));
  is("a question", draw(), ["bar:yes"]);
  is("in the page's colours", [has(C.text), has(C.amber)], [true, true]);
  is("y", press("y"), [true]);
  kitBar.offer(() => "mark 7", "i", "note", () => did.push("note"));
  is("an offer", draw(), ["bar:offer"]);
  is("any other key goes on", press("s"), [false]);
  kitBar.type("name", "m1", (v) => did.push("name " + v), (v) => v === "m2" ? "m2 is used already" : null);
  is("a line, its keys the page's own", draw(), ["bar:done", "bar:esc"]);
  press("Backspace", "2", "Enter");
  draw();
  is("refused, in red", [kitBar.isOpen(), has(C.red)], [true, true]);
  kitBar.letGo();
  press("Backspace", "3");
  // It has a caret, and a text box may do its typing.
  press("Home", "x");
  is("the caret", kitBar.value(), { text: "xm3", caret: 1 });
  press("Backspace", "ArrowUp", "Tab");
  kitBar.typed("m🎸3", 3);
  is("a box's", kitBar.value(), { text: "m🎸3", caret: 3 });
  press("Backspace");
  is("a whole character", kitBar.value(), { text: "m3", caret: 1 });
  kitBar.refuse("not yet"); draw();
  is("refused from outside", has(C.red), true);
  kitBar.tap("bar:done");
  // The most it takes, and what's said near it: a long line's only.
  kitBar.type("note", "n".repeat(49), () => {}, null, 60);
  is("room", kitBar.room(), "");
  press("n"); is("nearly", kitBar.room(), "10 left"); draw();
  kitBar.typed("é".repeat(70)); is("no more", [[...kitBar.value().text].length, kitBar.room()], [60, "no longer than this"]);
  press("x"); is("nor by a key", kitBar.value().text.length, 60); draw();
  kitBar.type("bars", "12", () => {}, null, 3); is("short", kitBar.room(), "");
  press("Escape"); is("dropped", kitBar.isOpen(), false);
  kitBar.choose(options());
  is("a choice", draw(), ["bar:opt:0", "bar:opt:1", "bar:opt:2"]);
  press("e", "x", "Enter");
  draw();
  is("not now", has(C.red), true);
  press("Backspace", "Backspace", "t", "Enter");
  is("a level", draw(), ["bar:opt:0", "bar:opt:1"]);
  press("Tab", "Enter");
  is("asked first", draw(), ["bar:yes"]);
  kitBar.tap("bar:yes");
  // The screen's own keys, by section, from the page's list as it stands.
  page.clear();
  const s = kitBar.screen((id) => did.push("tap " + id), [{ name: "quit", act: () => did.push("quit") }]);
  is("an empty screen", s.map((o) => o.name), ["quit"]);
  page.taps().push({ id: "k", name: "keep", section: "room", bar: true, disabled: false }, { id: "row:0" });
  kitBar.choose(kitBar.screen((id) => did.push("tap " + id), []));
  press("R", "Enter", "k", "Enter");
  is("done, in order", did, ["revert", "name m3", "trash", "tap k"]);
  return result();
}
function result() {
  is("nothing thrown", errors, []);
  return "held " + held + "; wrong " + wrong.length + (wrong.length ? ": " + wrong.join(" | ") : "") + "; drawn " + sum;
}
// For the screenshot: a choice, one Tab along.
function shown() { kitBar.choose(options()); press("Tab"); draw(); }
"##;

/// The table, read and done a step at a time. `table()` gives what `bar()` does, a check a step.
const LINES: &str = r##"
// The options from their lines, those `deep` spaces in and under them.
function level(lines, deep) {
  const out = [];
  while (lines.length && !lines[0].startsWith("case ")) {
    const set = lines[0].length - lines[0].trimStart().length;
    if (set < deep) break;
    if (set > deep) { out[out.length - 1].level = level(lines, set); continue; }
    const [, name, writes, more, faint] = lines.shift().trim().match(/^(.*?)(?: = (.*?))?(?: : (.*?))?( !)?$/);
    out.push({ name, writes, more, faint: !!faint });
  }
  return out;
}
// A step's words, each with what's in quotes after it.
function words(line) {
  const out = [];
  line.split('"').forEach((piece, i) => {
    if (i % 2) out[out.length - 1][1].push(piece);
    else for (const w of piece.split(/\s+/).filter(Boolean)) out.push([w, []]);
  });
  return out;
}
const NAMES = { enter: "Enter", esc: "Escape", tab: "Tab", back: "Tab", backspace: "Backspace", delete: "Delete",
  left: "ArrowLeft", right: "ArrowRight", up: "ArrowUp", down: "ArrowDown", home: "Home", end: "End" };
function keys(str) {
  for (const [, name, ch] of str.matchAll(/\{(\w+)\}|([^])/g)) {
    if (name && !NAMES[name]) wrong.push("no key " + name);
    if (!kitBar.key({ key: name ? NAMES[name] : ch, shiftKey: name === "back" })) wrong.push(str + ": a key went on to the page");
  }
}
// What's shown to click.
function offers() { return kitBar.s.which.concat(kitBar.offered().all.map((o) => o.name)); }
function table(text) {
  const lines = text.split("\n").filter((l) => l.trim() && !l.trim().startsWith("#"));
  if (lines.shift() !== "options") wrong.push("no options");
  const all = level(lines, 0);
  let name = "", got = {};
  for (const line of lines) {
    if (line.startsWith("case ")) {
      name = line.slice(5);
      kitBar.close(); kitBar.history = [];
      kitBar.line(all, (v) => { got.sent = v; });
      continue;
    }
    const said = words(line), [what, w] = said[0], want = {}, asked = {};
    got = {};
    if (what === "press") keys(w[0]);
    else if (what === "click") {
      const i = offers().indexOf(w[0]);
      if (i < 0 && !kitBar.isWaiting()) wrong.push(line + ": not offered");
      kitBar.s.opened = -1000;
      kitBar.tap("bar:opt:" + Math.max(0, i));
    }
    else if (what === "elsewhere") kitBar.letGo();
    else if (what === "refuse") { kitBar.refuse(w[0]); if (kitBar.s.wrong !== w[0]) wrong.push(line + ": not said"); }
    else if (what === "which") kitBar.which(w[0], w.slice(1));
    else if (what === "ask") kitBar.ask(w[0], () => { got.did = w[1]; });
    else wrong.push(line + ": no such step");
    said.slice(1).forEach(([k, v], i) => {
      if (k === "offers") asked.offers = v;
      else if (k === "hint") asked.hint = v[0];
      else if (k === "at") asked.at = +said[i + 2][0];
      else if (["closed", "asks", "waits"].includes(k)) want[k] = true;
      else if (["line", "dim", "sent", "did"].includes(k)) want[k] = v[0];
      else if (!/^\d+$/.test(k)) wrong.push(line + ": " + k + "?");
    });
    const drawn = draw().filter((id) => id.startsWith("bar:opt:")).length;
    if (!kitBar.isOpen()) got.closed = true;
    if (kitBar.use() === "ask") got.asks = true;
    if (kitBar.isWaiting()) got.waits = true;
    if (kitBar.use() === "line") {
      got.line = kitBar.value().text;
      if (kitBar.ending()) got.dim = kitBar.ending();
      if (asked.offers) { got.offers = offers(); want.offers = asked.offers; }
      if ("hint" in asked) { got.hint = kitBar.hint(); want.hint = asked.hint; }
      if ("at" in asked) { got.at = kitBar.value().caret; want.at = asked.at; }
      if (drawn !== offers().length) wrong.push(name + ": " + line + ": " + drawn + " drawn to click");
    }
    const sorted = (o) => Object.entries(o).sort(([a], [b]) => a < b ? -1 : 1);
    is(name + ": " + line, sorted(got), sorted(want));
  }
  return result();
}
// What a table can't say, as ui-panel's tests have it.
function rest() {
  const under = [{ name: "1 kick in", writes: "1" }, { name: "2 snare", writes: "2" }];
  const some = () => [{ name: "patch", level: [{ name: "ad 3", writes: "ad 3 >", level: () => under }] }, { name: "undo" }];
  let sent = [];
  const open = (o) => { sent = []; kitBar.line(o || some(), (v) => sent.push(v)); };
  // Options that come late keep what's typed, and a click isn't meant for what's just come up.
  open([]); keys("pat"); kitBar.options(some());
  is("late options", [kitBar.value().text, kitBar.ending()], ["pat", "ch"]);
  keys("{esc}"); kitBar.options(some()); kitBar.tap("bar:opt:1");
  is("just come up", sent, []);
  kitBar.choose([{ name: "play" }]); kitBar.options(some());
  is("not for another use", kitBar.s.levels[0].length, 1);
  kitBar.close(); kitBar.options(some());
  is("nor a closed one", kitBar.isOpen(), false);
  // An answer that comes after Esc opens nothing.
  open(); keys("undo{enter}{esc}"); kitBar.refuse("too late"); kitBar.which("too late", ["undo"]);
  is("too late", [sent, kitBar.isOpen(), kitBar.isWaiting(), kitBar.value()], [["undo"], false, false, null]);
  // A level given by a function; a held Enter opens it and doesn't send it.
  open(); keys("patch ad 3{enter}"); kitBar.key({ key: "Enter", repeat: true });
  is("a held Enter", [sent, offers()], [[], ["1 kick in", "2 snare"]]);
  // A question of its own closes as it did; one asked of a line, clicked, waits.
  kitBar.ask("start JACK?", () => sent.push("start")); keys("y");
  is("a question of its own", [sent, kitBar.isOpen()], [["start"], false]);
  open(); keys("undo{enter}"); kitBar.ask("undo?", () => sent.push("7")); kitBar.tap("bar:yes");
  is("asked of a line", [sent, kitBar.isWaiting()], [["undo", "7"], true]);
  // The tool may answer at once, and ask again at once.
  kitBar.line(some(), () => kitBar.refuse("at once")); keys("undo{enter}");
  is("answered at once", [kitBar.isWaiting(), kitBar.s.wrong], [false, "at once"]);
  // Of two whole names the longest, whichever comes first.
  const two = [{ name: "ad" }, { name: "ad 1", level: under }];
  for (const o of [two, two.slice().reverse()]) { open(o); keys("ad 1 "); is("the longest", offers(), ["1 kick in", "2 snare"]); }
  // A box that says again what the line holds doesn't stop Tab going round.
  open(); keys("{tab}"); kitBar.typed(kitBar.value().text, kitBar.value().caret); keys("{tab}");
  is("round, with a box", kitBar.value().text, "undo");
  // A chord isn't typed, AltGr's letter is, and a character of two halves is one.
  open(); kitBar.key({ key: "c", ctrlKey: true });
  kitBar.key({ key: "é", ctrlKey: true, altKey: true, getModifierState: (m) => m === "AltGraph" });
  kitBar.key({ key: "🎸" }); keys("a{left}{left}");
  is("before the guitar", kitBar.value(), { text: "é🎸a", caret: 1 });
  keys("{delete}{end}{backspace}");
  is("and without it", kitBar.value(), { text: "é", caret: 1 });
  // Lines of an earlier visit, no more than are remembered.
  kitBar.remember([" "].concat(Array.from({ length: 250 }, (_, i) => "take " + i)));
  open(); keys("{up}");
  is("remembered", [kitBar.history.length, kitBar.value().text], [200, "take 249"]);
  // What's drawn, and on a narrow bar the end of the line and what's wrong, one after the other.
  open(); keys("pat"); draw();
  is("typed, and its ending", [has(C.readout), has(C.dim), has(C.amber)], [true, true, true]);
  keys("m".repeat(200) + "{enter}"); draw();
  is("waiting", has(C.faint), true);
  kitBar.refuse("no such command, and quite a lot more to say about it than there is room for");
  for (const w of [240, 400, 900]) {
    FOOT.w = w; draw();
    const line = reach(C.readout), red = reach(C.red);
    is(w + " wide " + line + " " + red, line[1] < red[0] && red[1] < w - 5, true);
  }
  FOOT.w = 900;
  return result();
}
// How far along the bar a colour is, its first column and its last, inside the edge.
function reach(color) {
  const n = parseInt(color.slice(1, 7), 16), d = canvas.getContext("2d").getImageData(0, 4, 900, 18).data;
  let from = 900, to = -1;
  for (let i = 0; i < d.length; i += 4) if (d[i] === n >> 16 && d[i + 1] === ((n >> 8) & 255) && d[i + 2] === (n & 255)) {
    const x = (i / 4) % 900;
    if (x < 4 || x >= FOOT.w - 4) continue;
    from = Math.min(from, x); to = Math.max(to, x);
  }
  return [from, to];
}
// For the screenshots: a level opened with a Tab, and a line refused.
function lineShown(what) {
  const tracks = [{ name: "1 kick in", writes: "1" }, { name: "2 snare", writes: "2", faint: true }, { name: "10 vox", writes: "10" }];
  kitBar.line([{ name: "patch", level: tracks }, { name: "undo" }], () => {});
  if (what === "tab") keys("patch {tab}");
  else { keys("patch 12{left}{enter}"); kitBar.refuse("no track 12"); }
  draw();
}
"##;

/// A page's own text box doing the typing, as `bar.js` says to. `boxed()` checks both hold the same.
const BOX: &str = r##"
const box = document.body.appendChild(document.createElement("input")), sent = [];
function same() {
  const v = kitBar.value();
  if (!v) { box.disabled = true; return; }
  if (box.value !== v.text) box.value = v.text;
  if (box.selectionStart !== v.caret || box.selectionEnd !== v.caret) box.setSelectionRange(v.caret, v.caret);
}
box.addEventListener("input", () => { kitBar.typed(box.value, box.selectionStart); same(); });
box.addEventListener("keydown", (e) => {
  if (!["Enter", "Escape", "Tab", "ArrowUp", "ArrowDown"].includes(e.key)) return;
  kitBar.key(e); e.preventDefault(); same();
});
kitBar.line([{ name: "patch", level: [{ name: "ad 1", writes: "ad 1 >" }, { name: "ad 3", writes: "ad 3 >" }] }, { name: "undo" }], (v) => sent.push(v));
box.focus();
function boxed(what, text, dim) {
  is(what, [box.value, kitBar.value().text, kitBar.ending()], [text, text, dim || ""]);
  is(what + ": the caret", box.selectionStart, kitBar.value().caret);
}
"##;

/// A page that loads `script` and then runs `own` and the steps.
fn page(script: &str, own: &str) -> String {
    format!(
        "<!doctype html><meta charset=utf-8><body style=margin:0><canvas id=c width=900 height=26></canvas>\
         <script>window.errors=[];onerror=(m,f,l)=>errors.push(m+' line '+l)</script>\
         <script src={script}></script><script>{own}</script><script>{RUN}</script><script>{LINES}</script>"
    )
}

/// The kit's dark skin, for the page that has colours of its own to say the same with.
fn dark() -> &'static str {
    let at = ui_page::JS.find("\n  dark: {").expect("the kit's dark") + 9;
    let end = ui_page::JS[at..].find("\n  },").unwrap() + 4;
    &ui_page::JS[at..at + end]
}

/// Does `what` on both pages, each a function's call, and `shown` for a screenshot each: nothing
/// wrong, and the same drawn on both. Gives how many checks each `what` held.
fn on_both(name: &str, what: &[&str], shown: &[(&str, &str)]) -> Vec<usize> {
    let ladder = "const ladderColors = () => [];";
    let own = format!("{ladder}\n{}", OWN.replace("COLOURS", dark()));
    let files = [
        ("kit.html", &*page("page-kit.js", KIT)),
        ("own.html", &*page("bar.js", &own)),
        ("page-kit.js", ui_page::JS),
        ("bar.js", ui_page::BAR),
    ];
    let mut steps = vec![r#"["size", 940, 60]"#.to_string()];
    for p in ["kit", "own"] {
        steps.push(format!(r#"["nav", "{{root}}/{p}.html"]"#));
        steps.extend(what.iter().map(|w| tried(w)));
        for (shot, js) in shown {
            steps.push(eval(js));
            steps.push(format!(r#"["shot", "{shot}-{p}"]"#));
        }
    }
    let said = run(name, &files, &steps, std::env::var_os("BAR_SHOTS").map(PathBuf::from));
    let got = results(&said);
    assert_eq!(got.len(), 2 * what.len(), "{said}");
    assert!(got.iter().all(|g| g.contains("; wrong 0;")), "{said}");
    let (kit, own) = got.split_at(what.len());
    assert_eq!(kit, own, "the same on both, to the pixel");
    kit.iter().map(|g| g.split(';').next().unwrap().parse().unwrap()).collect()
}

/// A step that runs `js`, and says what was thrown.
fn tried(js: &str) -> String {
    eval(&format!(
        "(() => {{ try {{ held = 0; return {js}; }} catch (e) {{ return 'held 0; threw ' + e + ' / ' + errors.join('; '); }} }})()"
    ))
}

/// What each `result()` gave, from "held " on.
fn results(said: &str) -> Vec<&str> {
    said.lines().filter_map(|l| l.strip_prefix("eval: \"held ")).collect()
}

#[test]
fn the_bar_with_the_kit_and_on_its_own() {
    if asked() {
        on_both("bar", &["bar()"], &[("bar", "shown()")]);
    }
}

#[test]
fn a_whole_line_does_as_the_table_says() {
    if !asked() {
        return;
    }
    let table = format!("table({})", json(TABLE));
    let shown = [("line-tab", "lineShown('tab')"), ("line-refused", "lineShown('refused')")];
    let held = on_both("line", &[&table, "rest()"], &shown);
    // Every step of it, and the one check that nothing was thrown.
    let done = |l: &&str| {
        ["press ", "click ", "elsewhere ", "refuse ", "which ", "ask "].iter().any(|w| l.starts_with(w))
    };
    assert_eq!(held[0], TABLE.lines().filter(done).count() + 1, "every step of the table");
}

/// Typed as a tablet's keyboard does, the words put in the box with no key pressed.
#[test]
fn a_text_box_does_the_typing() {
    if !asked() {
        return;
    }
    let html = page("page-kit.js", KIT) + &format!("<script>{BOX}</script>");
    let files = [("box.html", &*html), ("page-kit.js", ui_page::JS)];
    let key = |k: &str| format!(r#"["key", "{k}"]"#);
    let put = |s: &str| format!(r#"["type", "{s}"]"#);
    let steps = [
        put("pat"),
        tried("boxed('typed', 'pat', 'ch')"),
        key("Tab"),
        tried("boxed('Tab, and back in the box', 'patch ')"),
        key("Tab"),
        key("Tab"),
        tried("boxed('Tab goes round', 'patch ad 3 >')"),
        put(" 14"),
        tried(
            "(box.setSelectionRange(12, 12), box.setRangeText('0', 12, 13, 'end'), box.dispatchEvent(new Event('input')), boxed('mended in the middle', 'patch ad 3 >014'))",
        ),
        tried("is('its caret', kitBar.value().caret, 13)"),
        key("Enter"),
        put("x"),
        tried("boxed('waiting, nothing typed', 'patch ad 3 >014')"),
        tried("(kitBar.refuse('no 014'), box.select(), 0)"),
        put("undo"),
        key("Enter"),
        tried("(kitBar.refuse('nothing staged'), 0)"),
        key("ArrowUp"),
        key("ArrowUp"),
        tried("boxed('an earlier line', 'patch ad 3 >014')"),
        key("ArrowDown"),
        tried("boxed('and the last', 'undo')"),
        key("Escape"),
        tried("boxed('taken back', '')"),
        key("Escape"),
        tried(
            "(is('closed', [kitBar.value(), box.disabled], [null, true]), is('sent', sent, ['patch ad 3 >014', 'undo']), held = 99, result())",
        ),
    ];
    let said = run("box", &files, &steps, None);
    let got = results(&said);
    assert!(got.len() == 1 && got[0].contains("; wrong 0;"), "{said}");
}
