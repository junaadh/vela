"use strict";
const say = (name, value) => console.log(name, value);
const show = (a) => {
  if (a === null || typeof a !== "object") return String(a);
  let out = [];
  for (let i = 0; i < a.length; i++) {
    out.push(i in a ? (typeof a[i] === "object" && a[i] !== null ? JSON.stringify(a[i]) : String(a[i])) : "hole");
  }
  return a.length + ":[" + out.join() + "]";
};
const run = (name, f) => {
  try { say(name, f()); } catch (e) { say(name, e.constructor.name + ": " + e.message); }
};
const num = (x, y) => x - y;
const changes = {
  none: () => {},
  write: (a) => { a[0] = 100; a[a.length - 1] = 200; },
  grow: (a) => { if (a.length < 9) a.push(50); },
  shrink: (a) => { a.length = 1; },
  empty: (a) => { a.length = 0; },
  popOne: (a) => { if (a.length) a.pop(); },
  drop: (a) => { delete a[1]; },
  undef: (a) => { a[2] = undefined; },
  freeze: (a) => { Object.freeze(a); },
  seal: (a) => { Object.seal(a); },
  noExtend: (a) => { Object.preventExtensions(a); },
  accessor: (a) => {
    if (Object.getOwnPropertyDescriptor(a, 1)?.get) return;
    let held = "g";
    Object.defineProperty(a, 1, { configurable: true, enumerable: true, get: () => held, set: (v) => { say("  set", v); held = v; } });
  },
  readOnly: (a) => { Object.defineProperty(a, 1, { writable: false }); },
  fixedLength: (a) => { Object.defineProperty(a, "length", { writable: false }); },
  throwLate: null,
};
const sizes = [2, 3, 4, 7, 8, 10, 11, 70];
const make = (n) => Array.from({ length: n }, (_, i) => (i * 7 + 3) % n);
for (const [name, change] of Object.entries(changes)) {
  for (const n of sizes) {
    run(name + " " + n, () => {
      const a = make(n);
      const pairs = [];
      let calls = 0;
      let result;
      try {
        result = a.sort((x, y) => {
          calls++;
          pairs.push(x + ":" + y);
          if (change === null) { if (calls === 2) throw new RangeError("half way"); }
          else if (calls === 1) change(a);
          return x - y;
        });
      } catch (e) {
        return e.constructor.name + ": " + e.message + " " + show(a) + " " + calls;
      }
      return (result === a) + " " + show(a) + " " + pairs.join(" ");
    });
    run("toSorted " + name + " " + n, () => {
      const a = make(n);
      let calls = 0;
      const got = a.toSorted((x, y) => {
        calls++;
        if (change === null) { if (calls === 2) throw new RangeError("half way"); }
        else if (calls === 1) change(a);
        return x - y;
      });
      return show(got) + " " + show(a) + " " + calls + " " + Object.isFrozen(got);
    });
  }
}

// Seen by the comparator: the array as it was.
run("seen", () => { const a = [3, 1, 2]; const seen = []; a.sort((x, y) => { seen.push(a.join()); return x - y; }); return seen.join(" "); });
run("seen toSorted", () => { const a = [3, 1, 2]; const seen = []; a.toSorted((x, y) => { seen.push(a.join()); return x - y; }); return seen.join(" "); });

// Objects the comparator removes from the array are still sorted and alive.
run("removed objects", () => {
  const a = [{ k: 3 }, { k: 1 }, { k: 2 }, { k: 0 }];
  a.sort((x, y) => {
    a[0] = a[1] = a[2] = a[3] = null;
    let junk;
    for (let i = 0; i < 20000; i++) junk = { i, s: "x" + i };
    return x.k - y.k;
  });
  return show(a);
});
run("removed strings, shrunk", () => {
  const a = ["c" + 1, "a" + 2, "d" + 3, "b" + 4];
  a.sort((x, y) => {
    a.length = 0;
    let junk;
    for (let i = 0; i < 20000; i++) junk = "y".repeat(20) + i;
    return x < y ? -1 : 1;
  });
  return show(a);
});

// Before the first comparison.
for (const [name, before] of Object.entries(changes)) {
  if (!before) continue;
  run("before " + name, () => { const a = [3, 1, 2, 0]; before(a); let calls = 0; try { a.sort((x, y) => (calls++, x - y)); } catch (e) { return e.constructor.name + " " + show(a) + " " + calls; } return show(a) + " " + calls; });
  run("before toSorted " + name, () => { const a = [3, 1, 2, 0]; before(a); return show(a.toSorted(num)) + " " + show(a); });
  run("before default " + name, () => { const a = [3, 1, 2, 0]; before(a); try { a.sort(); } catch (e) { return e.constructor.name + " " + show(a); } return show(a) + " " + show(a.toSorted()); });
}
run("frozen sorted", () => Object.freeze([1, 2]).sort());
run("frozen compare", () => Object.freeze([1, 2]).sort(num));
run("frozen one", () => show(Object.freeze([1]).sort(num)));
run("holes", () => { const a = [3, , 1, undefined, , 2]; const p = []; a.sort((x, y) => (p.push(x + ":" + y), x - y)); return show(a) + " " + p.join(" ") + " " + show([3, , 1, undefined, , 2].toSorted(num)); });
run("undefined only", () => show([undefined, 2, undefined, 1].sort(num)) + show([undefined, 2, undefined, 1].toSorted(num)) + show([undefined, undefined].toSorted()));

// Comparators of other kinds.
run("class", () => [2, 1].sort(class A {}));
run("class toSorted", () => [2, 1].toSorted(class A {}));
run("proxy", () => { let n = 0; const a = [3, 1, 2]; a.sort(new Proxy(num, { apply(f, t, args) { n++; return Reflect.apply(f, t, args); } })); return show(a) + " " + n; });
run("proxy that shrinks", () => { const a = [3, 1, 2]; a.sort(new Proxy(num, { apply(f, t, args) { a.length = 0; return Reflect.apply(f, t, args); } })); return show(a); });
run("bound", () => show([3, 1, 2].sort(num.bind(null))));
run("builtin", () => show([3, 1, 2].sort(Math.max)) + show(["b", "a"].sort(String.prototype.localeCompare.call.bind(String.prototype.localeCompare))));
run("results", () => show([3, 1, 2].sort(() => "-1")) + show([3, 1, 2].sort(() => ({ valueOf: () => 1 }))) + show([3, 1, 2].sort(() => NaN)) + show([3, 1, 2].sort((a, b) => a > b)));
run("bigint result", () => [2, 1].sort(() => 1n));
run("not a function", () => [2, 1].sort(5));
run("not a function toSorted", () => [2, 1].toSorted({}));
run("nested", () => show([[3, 1], [2, 0]].sort((x, y) => x.sort(num)[0] - y.sort(num)[0])));
run("reentrant", () => { const a = [4, 2, 3, 1]; let once = false; a.sort((x, y) => { if (!once) { once = true; a.sort((p, q) => q - p); } return x - y; }); return show(a); });

// Receivers that are not plain arrays.
run("array-like", () => JSON.stringify(Array.prototype.sort.call({ length: 3, 0: 3, 1: 1, 2: 2, 3: 9 }, num)));
run("array-like toSorted", () => show(Array.prototype.toSorted.call({ length: 3, 0: 3, 1: 1, 2: 2 }, num)));
run("proxy of array", () => { const log = []; const p = new Proxy([3, 1, 2], { set(t, k, v) { log.push(k); t[k] = v; return true; } }); Array.prototype.sort.call(p, num); return show(p) + " " + log.join(); });
run("subclass", () => { class L extends Array {} const l = L.of(3, 1, 2); const t = l.toSorted(num); l.sort(num); return show(l) + (l instanceof L) + show(t) + (t instanceof L); });
run("typed", () => String(Int32Array.of(3, 1, 2).sort((x, y) => x - y)) + " " + String(Float64Array.of(3, 1, 2).toSorted((x, y) => y - x)));
run("sort on typed", () => String(Array.prototype.sort.call(Int32Array.of(3, 1, 2), (x, y) => x - y)));
run("by text", () => show([10, 9, 1, "2", null, true, 3n].sort()) + show([10, 9, 1].toSorted()) + show([{ toString: () => "b" }, "a"].sort()));
run("symbol", () => [Symbol("s"), 1].sort());

// Prototypes with elements.
Array.prototype[1] = "proto";
const protoResults = [];
for (const a of [[3, , 1], [3, 2, 1], [, , 1]]) protoResults.push(show(a.sort()), show(a.toSorted()));
delete Array.prototype[1];
say("prototype element", protoResults.join(" "));
let sets = 0;
Object.defineProperty(Array.prototype, 0, { configurable: true, set() { sets++; }, get() { return "p0"; } });
const kept = [3, 2, 1];
kept.sort((x, y) => x - y);
const copied = kept.toSorted((x, y) => y - x);
const after = show(kept) + show(copied) + " " + sets;
delete Array.prototype[0];
say("prototype setter", after);

// Where a throw is from.
const where = (e) => e.stack.split("\n").slice(1, 3).map((l) => l.trim().replace(/ \(?\/.*$/, "")).join(" | ");
for (const method of ["sort", "toSorted"]) {
  try { [2, 1][method](function cmp() { throw new Error("x"); }); } catch (e) { say("stack " + method, where(e)); }
}
