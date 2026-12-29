"use strict";
// ---------- the command bar ----------
// Its own file (out of page-kit.js, 2026-12-28), so a page that draws for itself can load it
// without the rest of the kit (Dexter's). `ui_page::JS` has it with the kit, already told what to
// draw with; `ui_page::BAR` is this alone, and the page tells it, once, before it's drawn:
//   kitBar.on({ ctx: () => ctx, C, rrect, text, key, hit, hits: () => HITS })
// The canvas's context and the list of what can be tapped are functions, since a page may not have
// the one yet and may make the other anew each draw. C is the skin's colours, changed in place;
// rrect, text, key and hit are called as the kit's own are.
//
// STYLE.md, "The command bar": vi's command line, along the footer, in place of a pop-up. It takes
// every key while it's open. The page calls kitBar.key first thing in its key handler, kitBar.tap
// for a "bar:" hit, kitBar.letGo for a click anywhere else, and kitBar.draw last.
//
// An option is { name, faint (dimmed: refused as a mouse would be), act (a function), level (the
// next level's options, or a function giving them), ask (words: asked first, y does it) }. In a
// `line` it's { name, faint, level, writes (what goes in when it isn't the name), more (a hint for
// words to type after it that are in no list: "dB") }, and act and ask aren't used.
const KIT_NOT_KEYS = /^(Shift|Control|Alt|AltGraph|Meta|CapsLock|NumLock|ScrollLock|Dead|Unidentified)$/;
const kitBar = {
  s: null,
  given: null,
  // The lines handed over by `line`, the oldest first. A page that keeps them between visits saves
  // these and gives them back by remember().
  history: [],
  remember(lines) { this.history = lines.slice(-200).filter((l) => l.trim()); },
  on(given) { this.given = given; },
  isOpen() { return this.s !== null; },
  use() { return this.s && this.s.use; },
  close() { this.s = null; },
  // One key: y does it, anything else lets it go. Asked of a `line` that's waiting, y goes back to
  // waiting with the line kept, since the tool may yet refuse it or ask again.
  ask(said, yes) {
    const b = this.s, line = this.isWaiting() ? b : b && b.use === "ask" ? b.line : null;
    this.s = { use: "ask", said, yes, line };
  },
  yes() { const b = this.s; this.s = b.line; b.yes(); },
  // The very next key decides, with no timer: `letter` takes it up, Esc only closes it, and any
  // other key goes on and does what it does. `said` may be a function, for what's still coming.
  offer(said, letter, word, take) { this.s = { use: "offer", said, letter, word, take }; },
  // A line typed, of at most `most` characters (left out: any number). check(value) is what's
  // wrong with it, or null; while wrong the bar stays open. It never closes by itself.
  type(said, value, done, check, most) {
    this.s = { use: "type", said, text: value, caret: value.length, done, check, most: most || 0, wrong: null };
  },
  // A choice or a command: type to narrow, Tab the next, Enter does it, Esc up a level.
  choose(options) { this.s = { use: "choose", levels: [options], path: [], typed: "", sel: -1, wrong: null, opened: performance.now() }; },
  // A whole line of text, `patch ad 3 > 1`, which the options write themselves into: a click or Tab
  // writes one in, and one clicked with nothing to follow it sends the line. Enter after a level's
  // whole name opens it; otherwise done(text) has the line as it stands, a short word never
  // finished. Then the bar waits, open and taking every key, for close(), refuse(), ask() or
  // which(). How long to wait is the page's. The panel's `Bar::line` does the same, and both are
  // held to testdata/bar-line.txt.
  line(options, done) {
    this.s = { use: "line", options, done, text: "", caret: 0, waiting: false, wrong: null, said: "", which: [],
      stem: null, sel: -1, recall: -1, opened: performance.now() };
  },
  // Other options for an open line, what's typed kept: for a page that has to ask for them.
  options(options) {
    const b = this.s && this.s.use === "ask" ? this.s.line : this.s;
    if (!b || b.use !== "line") return;
    b.options = options; b.opened = performance.now();
    if (!b.which.length) { b.stem = null; b.sel = -1; }
  },
  // Whether a line handed over still wants its answer: not once Esc has left it, when one that
  // comes late is to open nothing.
  isWaiting() { return this.s !== null && this.s.use === "line" && this.s.waiting; },
  // The line won't do: it's kept to mend, with why in red until the next key. So is one of `type`'s.
  refuse(why) {
    if (this.use() === "type") { this.s.wrong = why; return; }
    if (this.use() !== "line") return;
    this.fresh();
    this.s.waiting = false; this.s.wrong = why;
  },
  // The line could be more than one: `said`, and whole lines to send in place of it.
  which(said, lines) {
    if (this.use() !== "line") return;
    this.fresh();
    Object.assign(this.s, { waiting: false, said, which: lines, opened: performance.now() });
  },
  // A text box may do the typing, of `line`'s and of `type`'s, for a tablet's keyboard, whose letters don't all come as key
  // presses. The box is the page's. On its `input` it calls typed() with what the box holds and
  // where its caret is; Enter, Esc, Tab and the up and down arrows it gives to key(). After either,
  // and after a tap, it puts value() back in the box: null when no line is being typed.
  typed(text, caret) {
    const b = this.s;
    if (!this.typing() || b.waiting) return;
    if (b.most) text = [...text].slice(0, b.most).join("");
    const at = Math.max(0, Math.min(text.length, caret == null ? text.length : caret));
    // Told what it holds already, Tab goes on round.
    if (text === b.text && at === b.caret) return;
    b.text = text; b.caret = at;
    if (b.use === "line") this.fresh(); else b.wrong = null;
  },
  // Whether there's a line being typed, `line`'s or `type`'s.
  typing() { return this.use() === "line" || this.use() === "type"; },
  value() { return this.typing() ? { text: this.s.text, caret: this.s.caret } : null; },
  // What a line of `type`'s says of its length, once it's near the most it takes: as the panel's.
  room() {
    const { most, text } = this.s, left = most - [...text].length;
    return !most || (left > 0 && (most < 30 || left * 6 > most)) ? "" : left > 0 ? left + " left" : "no longer than this";
  },
  // The screen's levels, as the keys drawn last time: a section is a level and its keys the options
  // in it; a key in no section is an option at the top. `extra`: levels of the tool's own, after.
  // Called between draws, so the list is the screen as it stands.
  screen(tap, extra) {
    const top = [], levels = new Map();
    for (const h of this.given.hits()) {
      if (!h.bar || !h.name) continue;
      const o = { name: h.name, faint: h.disabled, act: () => tap(h.id) };
      if (!h.section) { top.push(o); continue; }
      if (!levels.has(h.section)) { const level = []; levels.set(h.section, level); top.push({ name: h.section, level }); }
      levels.get(h.section).push(o);
    }
    return top.concat(extra || []);
  },
  matches() {
    const b = this.s, level = b.levels[b.levels.length - 1], t = b.typed.toLowerCase();
    return t ? level.filter((o) => o.name.startsWith(t)) : level;
  },
  take(o) {
    const b = this.s;
    if (o.faint) { b.wrong = o.name + ": not now"; return; }
    if (o.level) {
      b.levels.push(typeof o.level === "function" ? o.level() : o.level);
      b.path.push(o.name); b.typed = ""; b.sel = -1; b.wrong = null; b.opened = performance.now();
      return;
    }
    if (o.ask) { this.ask(o.ask, o.act); return; }
    this.s = null;
    o.act();
  },
  // ----- a line's own -----
  under(o) { return (typeof o.level === "function" ? o.level() : o.level) || []; },
  writes(o) { return o.writes || o.name; },
  // Whether a line goes on after it: not where it's faint, since the tool says why.
  goesOn(o) { return !o.faint && (this.under(o).length > 0 || !!o.more); },
  // Whether s begins with `head`, capitals or not.
  begins(s, head) {
    for (let i = 0; i < head.length; i++) if (i >= s.length || s[i].toLowerCase() !== head[i].toLowerCase()) return false;
    return true;
  },
  // How far a line goes down the options. An option is whole once what it writes is there with a
  // space after: the longest, where there are two. `whole`: where each begins; `at` and `rest`:
  // what's after them; `level`: the options that falls among; `more`: the last whole one's hint.
  walk(text) {
    const blank = (c) => c !== undefined && /\s/.test(c), whole = [];
    let at = 0, level = this.s.options, more = "";
    for (;;) {
      while (blank(text[at])) at++;
      const rest = text.slice(at);
      let o = null;
      for (const p of level) {
        const w = this.writes(p);
        if (this.begins(rest, w) && blank(rest[w.length]) && (!o || w.length >= this.writes(o).length)) o = p;
      }
      if (!o) return { whole, at, rest, level, more };
      whole.push(at);
      at += this.writes(o).length;
      level = this.under(o); more = o.more || "";
    }
  },
  // The options that what's typed is the start of, by what they write or by name.
  fits(w) { return w.level.filter((o) => this.begins(this.writes(o), w.rest) || this.begins(o.name, w.rest)); },
  // The next key: what was said, and what Tab was going round, are done with.
  fresh() { Object.assign(this.s, { wrong: null, said: "", which: [], stem: null, sel: -1 }); },
  put(text) { this.s.text = text; this.s.caret = text.length; },
  // An option written in with a space, and what's under it shown.
  open(text, at, o) {
    this.put(text.slice(0, at) + this.writes(o) + " ");
    this.fresh();
    this.s.opened = performance.now();
  },
  // The options shown to click, and where one goes in the line it goes in: those at the end of it,
  // or the ones Tab is going round.
  offered() {
    const b = this.s, text = b.stem === null ? b.text : b.stem, w = this.walk(text);
    const shown = !b.waiting && !b.which.length && (b.stem !== null || !w.rest);
    return { text, at: w.at, all: shown ? this.fits(w) : [] };
  },
  // The hint for what's typed next in words of one's own, or nothing.
  hint() {
    const b = this.s, w = this.walk(b.text);
    return !b.waiting && !b.which.length && b.stem === null && !w.rest ? w.more : "";
  },
  // The rest of the one option that fits, shown dim after the caret. With several, nothing.
  ending() {
    const b = this.s;
    if (b.waiting || b.wrong || b.which.length || b.stem !== null || b.caret < b.text.length) return "";
    const w = this.walk(b.text), fits = this.fits(w);
    if (!w.rest || fits.length !== 1) return "";
    return [this.writes(fits[0]), fits[0].name].find((s) => this.begins(s, w.rest)).slice(w.rest.length);
  },
  tab(back) {
    const b = this.s;
    const next = (n) => b.sel < 0 ? (back ? n - 1 : 0) : (b.sel + (back ? n - 1 : 1)) % n;
    if (b.which.length) { b.sel = next(b.which.length); this.put(b.which[b.sel]); return; }
    // Round from the letters it began with, or once one is written in only that one would fit.
    const from = b.stem === null ? b.text : b.stem, w = this.walk(from), fits = this.fits(w);
    if (!fits.length) return;
    if (fits.length === 1 && this.goesOn(fits[0])) { this.open(from, w.at, fits[0]); return; }
    b.sel = next(fits.length); b.stem = from; b.wrong = null;
    this.put(from.slice(0, w.at) + this.writes(fits[b.sel]));
  },
  // Takes back the letters begun, or the last option. False when there was nothing to.
  back() {
    const b = this.s, w = this.walk(b.text), at = w.rest ? w.at : w.whole.pop();
    if (at === undefined) return false;
    this.put(b.text.slice(0, at));
    this.fresh();
    b.opened = performance.now();
    return true;
  },
  // Handed over, and waited on.
  send() {
    const b = this.s, text = b.text.trim();
    if (!text) return;
    this.fresh();
    b.recall = -1; b.waiting = true;
    // Said again, it isn't another line: it's the last one.
    this.remember(this.history.filter((l) => l !== text).concat(text));
    b.done(text);
  },
  // A click on what's offered: written in, and sent if nothing is to follow it.
  pick(i) {
    const b = this.s;
    if (b.waiting) return;
    if (b.which.length) {
      if (i < b.which.length) { this.put(b.which[i]); this.send(); }
      return;
    }
    const { text, at, all } = this.offered(), o = all[i];
    if (!o) return;
    if (this.goesOn(o)) { this.open(text, at, o); return; }
    this.put(text.slice(0, at) + this.writes(o));
    this.send();
  },
  // The line before (`up`) or after the one shown, among those remembered. Past the newest it's empty.
  recall(up) {
    const b = this.s, all = this.history, i = b.recall + (up ? 1 : -1);
    if (i >= -1 && i < all.length) { b.recall = i; this.put(i < 0 ? "" : all[all.length - 1 - i]); }
    this.fresh();
  },
  lineKey(e) {
    const b = this.s, k = e.key;
    // A chord isn't typed, but for AltGr's letters.
    const altGr = e.getModifierState && e.getModifierState("AltGraph");
    if ((e.ctrlKey || e.altKey || e.metaKey) && !altGr) return;
    if (k === "Escape") { this.escape(); return; }
    if (b.waiting) return;
    // A held Enter would open a level and then send it.
    if (k === "Enter") { if (!e.repeat) this.enter(); return; }
    if (k === "Tab") { this.tab(e.shiftKey); return; }
    if (k === "ArrowUp" || k === "ArrowDown") { this.recall(k === "ArrowUp"); return; }
    this.edit(k);
    this.fresh();
  },
  // A key typed at the caret, or that moves it.
  edit(k) {
    const b = this.s;
    // A whole character each side of the caret: some are two of JavaScript's.
    const left = b.text.slice(0, b.caret), right = b.text.slice(b.caret);
    const before = ([...left].pop() || "").length, after = ([...right][0] || "").length;
    if (k === "Backspace") { b.text = left.slice(0, left.length - before) + right; b.caret -= before; }
    else if (k === "Delete") b.text = left + right.slice(after);
    else if (k === "ArrowLeft") b.caret -= before;
    else if (k === "ArrowRight") b.caret += after;
    else if (k === "Home") b.caret = 0;
    else if (k === "End") b.caret = b.text.length;
    else if ([...k].length === 1 && (!b.most || [...b.text].length < b.most)) { b.text = left + k + right; b.caret += k.length; }
  },
  enter() {
    const b = this.s;
    if (b.use === "line") {
      const w = this.walk(b.text), typed = w.rest.trimEnd();
      const is = (s) => s.length === typed.length && this.begins(s, typed);
      const o = w.level.find((o) => is(this.writes(o))) || w.level.find((o) => is(o.name));
      // One of the lines `which` gave is whole, and goes as it is.
      if (o && !o.faint && this.under(o).length && (b.sel < 0 || !b.which.length)) this.open(b.text, w.at, o);
      else this.send();
      return;
    }
    if (b.use === "type") {
      const why = b.check ? b.check(b.text) : null;
      if (why) { b.wrong = why; return; }
      this.s = null;
      b.done(b.text);
      return;
    }
    const m = this.matches();
    if (b.typed && !m.length) { b.wrong = "no " + b.typed + " here"; return; }
    if (b.typed || b.sel >= 0) this.take(m[Math.max(0, b.sel)]);
  },
  escape() {
    const b = this.s;
    if (b.use === "line" && !b.waiting && this.back()) return;
    if (b.use !== "choose" || !b.path.length) { this.s = null; return; }
    b.levels.pop(); b.path.pop(); b.typed = ""; b.sel = -1; b.wrong = null; b.opened = performance.now();
  },
  // True when the bar took the key: only an offer lets one go on.
  key(e) {
    const b = this.s, k = e.key;
    if (!b) return false;
    if (KIT_NOT_KEYS.test(k)) return true;
    // A held key's repeat isn't the next key: it would close what it just opened.
    if (e.repeat && (b.use === "ask" || b.use === "offer")) return true;
    if (b.use === "ask") {
      if (k === "y") this.yes(); else this.s = null;
      return true;
    }
    if (b.use === "offer") {
      this.s = null;
      if (k === b.letter) { b.take(); return true; }
      return k === "Escape";
    }
    if (b.use === "line") { this.lineKey(e); return true; }
    if (k === "Escape") { this.escape(); return true; }
    if (k === "Enter") { this.enter(); return true; }
    if (b.use === "type") {
      this.edit(k);
      b.wrong = null;
      return true;
    }
    if (k === "Tab") {
      const n = this.matches().length;
      if (n) b.sel = b.sel < 0 ? (e.shiftKey ? n - 1 : 0) : (b.sel + (e.shiftKey ? n - 1 : 1)) % n;
      return true;
    }
    // Backspace on an empty bar does nothing, so a held one can't run on into the tool's.
    if (k === "Backspace") b.typed = b.typed.slice(0, -1);
    else if (k.length === 1) b.typed += k;
    else return true;
    b.sel = -1; b.wrong = null;
    return true;
  },
  // A click on the bar: true. For "bar:" hits. An option is ignored just after a level opens, so
  // the second half of a double-click doesn't land on what's appeared under the pointer.
  tap(id) {
    const b = this.s, what = id.slice(4);
    if (!b) return;
    if (what === "yes") this.yes();
    else if (what === "offer") { this.s = null; b.take(); }
    else if (what === "done") this.enter();
    else if (what === "esc") this.escape();
    else if (what.startsWith("opt:") && performance.now() - b.opened >= 300) {
      if (b.use === "line") this.pick(+what.slice(4)); else this.take(b.levels[b.levels.length - 1][+what.slice(4)]);
    }
  },
  // A click anywhere else: a line being typed stays; anything else is let go.
  letGo() { if (this.s && this.s.use !== "type" && this.s.use !== "line") this.s = null; },
  // Along r. `idle`: what's said while it's closed.
  draw(r, idle) {
    const { C, rrect, text, key, hit } = this.given, ctx = this.given.ctx();
    const b = this.s, font = "700 13px monospace", y = r.y + r.h / 2 + 0.5, end = r.x + r.w - 10;
    rrect(r, 3, C.well, b ? C.amber : C.rule);
    if (!b) { if (idle) text(idle, r.x + 10, y, "700 11px sans-serif", C.faint); return; }
    let x = r.x + 10;
    const width = (str) => { ctx.font = font; return ctx.measureText(str).width; };
    const say = (str, color, id) => {
      const w = width(str);
      text(str, x, y, font, color);
      if (id) hit({ x: x - 5, y: r.y, w: w + 10, h: r.h }, id);
      x += w;
    };
    const said = typeof b.said === "function" ? b.said() : b.said;
    if (b.use === "ask") { say(said + "  ", C.text); say("y", C.amber, "bar:yes"); say("  anything else lets it go", C.faint); return; }
    if (b.use === "offer") { say(said + "  ", C.text); say(b.letter + " " + b.word, C.dim, "bar:offer"); return; }
    const each = Math.max(1, width("M"));
    // As much of the line as `fit` characters show around the caret, and the caret.
    const line = (fit) => {
      const chars = [...b.text], at = [...b.text.slice(0, b.caret)].length, from = at >= fit ? at + 1 - fit : 0;
      const caret = x + width(chars.slice(from, at).join(""));
      say(chars.slice(from, from + fit).join(""), C.readout);
      ctx.fillStyle = C.amber; ctx.fillRect(caret, r.y + 4, 1.5, r.h - 8);
    };
    if (b.use === "type") {
      say(said + "  ", C.dim);
      line(Math.max(2, Math.floor((end - 146 - x) / each)));
      const why = b.wrong || this.room();
      if (why) say("   " + why, b.wrong ? C.red : C.faint);
      key({ x: r.x + r.w - 142, y: r.y + 2, w: 70, h: r.h - 4 }, "DONE", "bar:done", { bar: false });
      key({ x: r.x + r.w - 68, y: r.y + 2, w: 64, h: r.h - 4 }, "CANCEL", "bar:esc", { bar: false });
      return;
    }
    // Names to click, greyed, a faint one fainter; scrolled so the one Tab's on shows.
    const gap = 18;
    const list = (all, sel) => {
      let first = 0;
      const upTo = (a) => all.slice(a, sel + 1).reduce((t, o) => t + width(o.name) + gap, 0);
      while (sel >= 0 && first < sel && x + upTo(first) > end - 20) first++;
      for (let i = first; i < all.length; i++) {
        if (x + width(all[i].name) > end - 20) { say("…", C.faint); break; }
        say(all[i].name, i === sel ? C.text : all[i].faint ? C.faint : C.dim, "bar:opt:" + i);
        x += gap;
      }
    };
    if (b.use === "line") {
      say(":", C.amber);
      const room = end - x;
      const cut = (str) => {
        const all = [...str], fit = Math.max(0, Math.floor((end - x) / each));
        return all.length <= fit ? str : fit ? all.slice(0, fit - 1).join("") + "…" : "";
      };
      let [what, color] = b.wrong ? [b.wrong, C.red] : b.waiting ? ["…", C.faint] : [b.said, C.text];
      if (what) what = "   " + what;
      // What's said of the line has its room first, so a long line can't hide it. The line shows
      // as much as fits around the caret.
      line(Math.max(2, Math.floor(Math.max(room - width(what), Math.min(20 * each, room)) / each)));
      say(this.ending(), C.dim);
      what = cut(what);
      say(what, color);
      x += what ? gap : 8;
      const hint = cut(this.hint());
      if (hint) { say(hint, C.faint); x += gap; }
      if (x < end - 20) list(b.which.length ? b.which.map((name) => ({ name })) : this.offered().all, b.sel);
      return;
    }
    say(":" + b.path.join(" ") + (b.path.length ? " " : ""), C.amber);
    if (b.typed) {
      const m = this.matches()[Math.max(0, b.sel)];
      say(b.typed + "▌", C.readout);
      if (m) say(m.name.slice(b.typed.length), C.dim);
      if (b.wrong) say("   " + b.wrong, C.red);
      return;
    }
    if (!b.path.length) x += 8;
    list(b.levels[b.levels.length - 1], b.sel);
    if (b.wrong) { x += 4; say(b.wrong, C.red); }
  },
};
