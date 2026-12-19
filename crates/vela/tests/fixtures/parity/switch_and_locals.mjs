// `switch` by table, fused branches, and locals used where they are; `switch_and_locals.cjs` is
// the same code in a file of its own program.
const out = [];
const line = (name, f) => {
  let text;
  try {
    const value = f();
    text = typeof value === "string" ? value : JSON.stringify(value);
  } catch (error) {
    text = error.name + " " + (error instanceof Error);
  }
  out.push(name + ": " + text);
};
const odd = { valueOf: () => "alpha", toString: () => "alpha" };
const computed = (...parts) => parts.join("");

// Switches on strings: every case, values that are no case, and strings made at run time.
const words = (v) => {
  switch (v) {
    case "a": return 1;
    case "alpha": return 2;
    case "": return 3;
    case "alphabet soup with many letters": return 4;
    case "alphabet soup with more letters": return 5;
    case "na\u{ef}ve": return 6;
    case "\u{65e5}\u{672c}\u{8a9e}": return 7;
    case "\u{d83d}": return 8;
    case "a": return 9;
    case "__proto__": return 10;
    default: return 0;
  }
};
line("string cases", () => ["a", "alpha", "", "alphabet soup with many letters", "alphabet soup with more letters", "na\u{ef}ve", "\u{65e5}\u{672c}\u{8a9e}", "\u{d83d}", "\u{1f600}", "__proto__", "alph", "alphb", "A"].map(words));
line("computed strings", () => [computed("al", "pha"), computed("alphabet soup with ", "many letters"), computed("alphabet soup with ", "mamy letters"), "xalphax".slice(1, 6), "\u{65e5}\u{672c}\u{8a9e}x".slice(0, 3), "x".slice(1), computed("na\u{ef}", "ve"), "\u{1f600}".slice(0, 1), String.fromCharCode(97)].map(words));
line("a wide string with narrow units", () => words("\u{65e5}alpha".slice(1)));
line("what is no string", () => [undefined, null, 0, 1, NaN, true, odd, ["alpha"], new String("alpha"), Symbol("a"), 1n, words].map(words));
line("one-letter and long words", () => {
  const f = (v) => { switch (v) { case "x": return 1; case "y": return 2; case "xy": return 3; case "yx": return 4; case "xyxyxyxyxyxyxyxyxyxyxyxyxy": return 5; case "xyxyxyxyxyxyyxxyxyxyxyxyxy": return 6; } };
  return ["x", "y", "xy", "yx", "xy".repeat(13), "xyxyxyxyxyxyyxxyxyxyxyxyxy", "xyx", "z"].map((v) => f(v) ?? "none");
});

// On numbers, and on both.
const numbers = (v) => {
  switch (v) {
    case 0: return "zero";
    case 1: return "one";
    case 1.5: return "one and a half";
    case 2: return "two";
    case 1: return "never";
    case 4294967296: return "2^32";
    case 1e308: return "big";
    case 0x10: return "sixteen";
  }
  return "no";
};
line("number cases", () => [0, -0, 1, 1.5, 2, 3, 4294967296, 1e308, 16, NaN, Infinity, "1", true, null, undefined, 1n, { valueOf: () => 1 }, 3 - 2, 0.5 + 1].map(numbers));
line("both kinds", () => {
  const f = (v) => { switch (v) { case 1: return "n1"; case "1": return "s1"; case 2: return "n2"; case "2": return "s2"; case "two": return "word"; default: return "no"; } };
  return [1, "1", 2, "2", "two", 3, "3", false].map(f);
});

// Falling through, with the default anywhere, and leaving in every way.
line("falls through", () => ["a", "b", "c", "d", "e"].map((v) => {
  let seen = "";
  switch (v) { case "a": seen += "a"; case "b": seen += "b"; break; default: seen += "*"; case "c": seen += "c"; case "d": seen += "d"; }
  return seen;
}));
line("default first", () => [1, 2, 3, 4, 5].map((v) => {
  let seen = "";
  switch (v) { default: seen += "*"; case 1: seen += 1; break; case 2: seen += 2; case 3: seen += 3; case 4: { seen += 4; } }
  return seen;
}));
line("empty cases and no default", () => ["a", "b", "c", "d", "e"].map((v) => { let r = "-"; switch (v) { case "a": case "b": case "c": r = "abc"; break; case "d": } return r; }));
line("in loops", () => {
  const seen = [];
  outer: for (const v of ["go", "skip", "go", "stop", "go"]) {
    for (let i = 0; i < 2; i++) {
      switch (v) { case "skip": continue outer; case "stop": break outer; case "go": seen.push(v + i); continue; case "other": break; }
      seen.push("never");
    }
  }
  return seen;
});
line("a loop that is a switch", () => {
  let state = "start", steps = [];
  for (;;) {
    switch (state) { case "start": state = "middle"; break; case "middle": state = steps.length > 4 ? "end" : "back"; break; case "back": state = "middle"; break; case "end": return steps; }
    steps.push(state);
  }
});
line("leaving through finally", () => ["a", "b", "c", "d", "e"].map((v) => {
  const log = [];
  const f = () => { for (;;) { try { switch (v) { case "a": return "ra"; case "b": throw new RangeError("b"); case "c": log.push("c"); break; case "d": log.push("d"); } break; } catch (error) { log.push(error.name); return "caught"; } finally { log.push("f"); } } return "end"; };
  return f() + log.join("");
}));
line("a switch in a generator", () => {
  function* f() { let v = "a"; for (;;) { switch (v) { case "a": v = yield 1; break; case "b": v = yield 2; break; case "c": v = yield 3; break; case "d": return 4; default: v = yield "?"; } } }
  const g = f();
  return [g.next(), g.next("b"), g.next("c"), g.next("x"), g.next("d"), g.next("a")].map((r) => r.value ?? "end");
});
line("a case past a let", () => {
  const f = (v) => { switch (v) { case "a": let x = "set"; case "b": return x; case "c": x = 1; return x; case "d": return typeof x; } };
  return ["a", "b", "c", "d"].map((v) => { try { return f(v); } catch (error) { return error.name; } });
});
line("typeof", () => [1, "s", true, undefined, null, {}, () => 1, Symbol(), 1n].map((v) => { switch (typeof v) { case "number": return 1; case "string": return 2; case "boolean": return 3; case "undefined": return 4; case "function": return 5; case "symbol": return 6; case "bigint": return 7; default: return 8; } }));
line("cases that are evaluated", () => {
  const log = [], t = (v) => (log.push(v), v);
  switch (t("c")) { case t("a"): case t("b"): case t("c"): case t("d"): log.push("in"); }
  return log;
});
line("many cases", () => {
  const all = Array.from({ length: 300 }, (_, i) => (i % 2 ? "key" + i * 7919 : i * 1.25));
  const f = new Function("v", "switch (v) {" + all.map((v, i) => "case " + JSON.stringify(v) + ": return " + i + ";").join("") + "} return -1;");
  return [all.every((v, i) => f(v) === i), f("key"), f(0.1), f("0")];
});

// Branches on === and !==, with either side next, and on ! and truth.
line("equality branches", () => {
  const values = [0, -0, NaN, 1, "", "a", "abcdef", computed("abc", "def"), "abcdeg", "abcdefg", true, false, null, undefined, 1n, odd, "\u{65e5}\u{672c}\u{8a9e}", "\u{65e5}\u{672c}\u{8a9e}x".slice(0, 3)];
  return values.map((a) => values.map((b) => {
    let r = 0;
    if (a === b) r += 1;
    if (a !== b) r += 2; else r += 4;
    if (!(a === b)) r += 8;
    if (!!(a !== b)) { } else r += 16;
    r += a === b ? 32 : 64;
    while (a !== b) { r += 128; break; }
    do { r += 256; } while (a === b && r < 600);
    return r;
  }).join(" "));
});
line("truth", () => [0, 1, NaN, "", "a", null, undefined, {}, 0n, 1n, false, true].map((v) => {
  let r = "";
  if (v) r += "t"; else r += "f";
  if (!v) r += "f"; else r += "t";
  if (!!v) r += "t";
  if (!!!v) r += "f";
  r += !v ? "n" : "y";
  const not = !v;
  if (not) r += "N";
  return r + (not === !v);
}));
line("order, with NaN", () => [[1, 2], [2, 1], [NaN, 1], [1, NaN], ["a", "b"], ["b", 1]].map(([a, b]) => [!(a < b) ? 1 : 0, !(a > b) ? 1 : 0, a < b ? 1 : 0, !!(a > b) ? 1 : 0].join("")));

// Locals read and written where they are.
line("a read is of the value then", () => {
  let x = 1;
  const r = [x, (x = 2), x, x++, x, ++x, x + (x = 10) + x, x];
  const args = (...a) => a.join();
  return [r, args(x, (x = 5), x, x--, x), (x = x * 2 - x), x];
});
line("a call that takes what it replaces", () => {
  let x = "a", o = { n: { n: { v: 1 } }, add(v) { return { n: this, v }; } };
  for (let i = 0; i < 3; i++) x = ((v) => v + i)(x);
  x = x.concat(x, x);
  x = [x, x];
  x = x.map((v) => v.length);
  let p = o; p = p.n; p = p.n; p = p.v;
  let q = o; q = q.add(q); q = q.v === o;
  let k = "k"; k = { k: "j" }[k]; k = [k][0];
  return [x, p, q, k];
});
line("an assignment that fails", () => {
  let x = "kept", y = "kept";
  const fail = () => { throw new Error("no"); };
  try { x = fail(); } catch { }
  try { x = null.field; } catch { }
  try { x = undefined(); } catch { }
  try { x = 1n + 1; } catch { }
  try { x = { get a() { return fail(); } }.a; } catch { }
  try { y = (y = "new", fail()); } catch { }
  try { x = missing; } catch { }
  try { x = 1 in 1; } catch { }
  return [x, y];
});
line("getters and conversions into a local", () => {
  let x = { get a() { return "got"; } }; x = x.a;
  let y = { valueOf: () => 4 }; y = y * y; y = y + { toString: () => "!" };
  let z = { valueOf: () => 1 }; z = z < { valueOf: () => 2 };
  let w = new Proxy({}, { get: (_, k) => "p" + String(k), has: () => true }); const has = "q" in w; w = w.name;
  return [x, y, z, w, has];
});
line("before initialization", () => {
  const f = [
    () => { x; let x = 1; },
    () => { x = 1; let x; },
    () => { let x = x + 1; },
    () => { typeof x; let x; },
    () => { for (let i = 0; i < 2; i++) { if (i === 1) y; let y = i; } return "fine"; },
    () => { for (let i = 0; i < 2; i++) { let y = i; if (i === 1) { y; return z; } let z = 1; } },
    () => { const f = () => x; f(); let x = 1; },
    () => { if (true) { a: { if (false) break a; x; } } let x; },
    () => { let x = 1; { x; let y = x; { y; y2; } let y2; } },
    () => { try { x; } catch (error) { return error.name; } let x; },
    () => { try { x = 5; } finally { } let x; },
    () => { let x; return x; },
    () => { let x; { x = 2; } return x; },
    () => { do { var go = false; let x = 1; x = x + 1; if (x !== 2) go = true; } while (go); return "fine"; },
    (a = b, b = 1) => a,
    (a = 1, b = a) => a + b,
  ];
  return f.map((f) => { try { return f() ?? "undefined"; } catch (error) { return error.name; } });
});
line("after a handler", () => {
  const log = [];
  let a = "a";
  try { a = "b"; throw 1; } catch { log.push(a); a = "c"; } finally { log.push(a); }
  log.push(a);
  for (let i = 0; i < 3; i++) { let b = i; try { if (i === 1) throw i; b = b + 10; } catch (e) { b = e - 5; } log.push(b); }
  return log;
});
line("a closure sees each write", () => {
  let x = 1; const read = () => x, write = (v) => { x = v; };
  const log = [x, read()]; x = 2; log.push(x, read()); write(3); log.push(x, x + (write(4), x), read());
  for (let i = 0; i < 2; i++) { const j = i; log.push((() => j)()); }
  return log;
});
line("across a yield", () => {
  function* g(a) { let b = a; b = yield b; let c = b; b = b + (yield b) + c; try { c = yield b; } catch (e) { c = e; } return [a, b, c]; }
  const i = g(1);
  return [i.next(), i.next(2), i.next(3), i.throw("t")].map((r) => r.value);
});
line("typed and not", () => {
  const f = (n) => { let t = 0, s = ""; for (let i = 0; i < n; i++) { t = t + i; s = s + t; if (t !== i) t = t - 1; } return s + t; };
  return [f(6), f("3"), f(null)];
});
// Comparisons with a constant, in branches and as values.
line("compared with a constant", () => {
  const values = [undefined, null, true, false, 0, -0, 1, -1, -1010, -1011, 64511, 64512, 1e21, 0.5, NaN, "", "0", "undefined", {}, [], class {}, () => 1, new Proxy({}, {}), new Proxy(() => 1, {}), Symbol(), 0n, 1n, new String(""), "ab".slice(2)];
  return values.map((v) => {
    let r = "";
    if (v === undefined) r += "u"; if (undefined !== v) r += "U"; if (void 0 === v) r += "v";
    if (v === null) r += "n"; if (v !== null) r += "N";
    if (v === true) r += "t"; if (false === v) r += "f"; if (!(v !== false)) r += "F";
    if (v == null) r += "="; if (null != v) r += "!"; if (v == undefined) r += "~";
    if (v === 0) r += "0"; if (v === -0) r += "o"; if (1 === v) r += "1"; if (v === -1) r += "m";
    if (v === -1010) r += "a"; if (v === -1011) r += "b"; if (v === 64511) r += "c"; if (v === 64512) r += "d"; if (v === 1e21) r += "e"; if (v === 0.5) r += "h"; if (v === NaN) r += "never";
    if (v === "") r += "s"; if (v !== "") r += "S"; if (v === "undefined") r += "x";
    r += (v ?? "nullish") === "nullish" ? "?" : "."; r += v?.x === undefined ? "" : "never";
    const not = v !== undefined, is = v === null; return r + not + is;
  });
});
line("typeof compared", () => {
  const kinds = ["undefined", "object", "boolean", "number", "string", "function", "symbol", "bigint"];
  const values = [undefined, null, true, 1, "s", {}, [], class {}, () => 1, new Proxy({}, {}), new Proxy(() => 1, {}), new Proxy(class {}, {}), Symbol(), 1n, Map, new Map(), /x/, new Date(0)];
  return values.map((v) => {
    let r = "";
    if (typeof v === "undefined") r += "u"; if (typeof v === "object") r += "o"; if ("boolean" === typeof v) r += "b"; if (typeof v === "number") r += "n";
    if (typeof v !== "string") r += "S"; if (typeof v === "function") r += "f"; if (!(typeof v === "symbol")) r += "Y"; if (typeof v === "bigint") r += "i";
    if (typeof v === "function" && v !== null || typeof v === "object" && v) r += "+";
    if (typeof v === "nothing") r += "never";
    return r + kinds.filter((kind) => typeof v === kind) + (typeof v === kinds.find((kind) => kind === typeof v));
  });
});
line("typeof reads the value then", () => { let x = 1; const r = []; if (typeof x === ((x = "s"), "number")) r.push("number"); if (((x = 2), "string") === typeof x) r.push("never"); if (typeof missing === "undefined") r.push("missing"); return r; });
line("conditions in conditions", () => {
  const log = [], t = (v, k) => (log.push(k), v);
  const f = (a, b, c) => {
    const r = [];
    if (t(a, "a") && t(b, "b") || t(c, "c")) r.push(1); else r.push(0);
    if (!(t(a, "a") || !t(b, "b")) && !!t(c, "c")) r.push(2);
    r.push((t(a, "a") || t(b, "b")) && t(c, "c") ? "y" : "n", a && b ? c ? 1 : 2 : c ? 3 : 4);
    let n = 0; while (n < 3 && (a || n < 1) && !(b && n === 2)) n++;
    do n++; while (n < 5 && c); for (let i = 0; i < 4 && (c || i < 2); i++) n += i;
    return r.join("") + n + (a && b || c) + [1, (a ? b && c : !c) ? "p" : "q", 2].join("");
  };
  const all = [0, 1, 2, 3, 4, 5, 6, 7].map((i) => f(!!(i & 1), !!(i & 2), !!(i & 4)));
  return [all, log.join("")];
});
line("a condition that assigns", () => { let x, y = 0; const r = []; if ((x = 5) && x === 5 && (y = x + 1, y > x)) r.push(x, y); while ((x -= 1) && x !== 2) r.push(x); return r; });
line("constant conditions", () => { let n = 0; while (true) { if (++n > 3) break; } do { n++; } while (false); if (false) n = "never"; if (1 && "" || 0) n = "never"; return n; });
line("values nobody reads", () => {
  const log = [], t = (v, k) => (log.push(k), v);
  for (let i = 0; i < 8; i++) {
    const a = !!(i & 1), b = !!(i & 2), c = !!(i & 4);
    t(a, "a") && t(b, "b"); t(a, "a") || (t(b, "b"), t(c, "c")); t(a, "a") ? t(b, "b") && t(c, "c") : t(c, "d") || t(b, "e");
    !(t(a, "a") && t(b, "f")); void (t(b, "g") || t(c, "h")); (a || b) && c && t(0, "i"); a ?? t(0, "never"); null ?? t(0, "j");
    (t(a, "k") ? b : c) ? t(0, "l") : b && (c ? t(0, "m") : t(0, "n"));
  }
  let x = 0, y = 1; x && (y = 2), y === 1 && (x = 5, y += x); (x > 4 || (y = 0)) && x++; y, x;
  for (let i = 0; i < 4; i++, i === 2 && (x += 10)) x++;
  const held = [x, (x && (y = 9), y), (y && x ? (x = 1) : 0, x), log.length && (log.length > 3 ? (y++, "p") : "q", y)];
  let typed = 1; typed && (typed = "s"); typed === "s" || t(0, "never");
  const f = (n) => { let total = 0; for (let i = 0; i < n; i++) i % 2 ? (total = total + i) : i && (total = total - "1"); return total; };
  try { x && null.field; } catch (error) { log.push(error.name); } try { (() => { z && 1; let z; })(); } catch (error) { log.push(error.name); }
  return [log.join(""), held, x, y, typed, f(6)];
});
out.join("\n");
