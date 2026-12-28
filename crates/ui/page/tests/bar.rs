//! The command bar in a browser, on two pages: one on the whole kit, as BRR's is, and one with a
//! `C`, a `ctx`, a `hit` and a list of its own, which loads the bar alone, as Dexter's is to. The
//! same is done on both, and the bars drawn come out the same. Only with `SUITE_PAGE_TEST=1`:
//! Falkon offscreen (`browser`). `BAR_SHOTS=DIR` keeps the screenshots, to look at.

mod browser;

use browser::{asked, eval, run};
use std::path::PathBuf;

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
  kitBar.tap("bar:done");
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
  is("nothing thrown", errors, []);
  return "held " + held + "; wrong " + wrong.length + (wrong.length ? ": " + wrong.join(" | ") : "") + "; drawn " + sum;
}
// For the screenshot: a choice, one Tab along.
function shown() { kitBar.choose(options()); press("Tab"); draw(); }
"##;

/// A page that loads `script` and then runs `own` and the steps.
fn page(script: &str, own: &str) -> String {
    format!(
        "<!doctype html><meta charset=utf-8><body style=margin:0><canvas id=c width=900 height=26></canvas>\
         <script>window.errors=[];onerror=(m,f,l)=>errors.push(m+' line '+l)</script>\
         <script src={script}></script><script>{own}</script><script>{RUN}</script>"
    )
}

/// The kit's dark skin, for the page that has colours of its own to say the same with.
fn dark() -> &'static str {
    let at = ui_page::JS.find("\n  dark: {").expect("the kit's dark") + 9;
    let end = ui_page::JS[at..].find("\n  },").unwrap() + 4;
    &ui_page::JS[at..at + end]
}

#[test]
fn the_bar_with_the_kit_and_on_its_own() {
    if !asked() {
        return;
    }
    let ladder = "const ladderColors = () => [];";
    let own = format!("{ladder}\n{}", OWN.replace("COLOURS", dark()));
    let files = [
        ("kit.html", &*page("page-kit.js", KIT)),
        ("own.html", &*page("bar.js", &own)),
        ("page-kit.js", ui_page::JS),
        ("bar.js", ui_page::BAR),
    ];
    let bar =
        "(() => { try { return bar(); } catch (e) { return 'threw ' + e + ' / ' + errors.join('; '); } })()";
    let mut steps = vec![r#"["size", 940, 60]"#.to_string()];
    for p in ["kit", "own"] {
        steps.push(format!(r#"["nav", "{{root}}/{p}.html"]"#));
        steps.push(eval(bar));
        steps.push(eval("shown()"));
        steps.push(format!(r#"["shot", "bar-{p}"]"#));
    }
    let said = run("bar", &files, &steps, std::env::var_os("BAR_SHOTS").map(PathBuf::from));
    let got: Vec<&str> =
        said.split("held ").skip(1).map(|s| s.split(['"', '\n', '\'']).next().unwrap()).collect();
    assert!(got.len() == 2 && got[0].contains("; wrong 0;"), "{said}");
    assert_eq!(got[0], got[1], "the same on both, to the pixel");
}
