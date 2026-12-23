"use strict";
const say = (name, value) => console.log(name, value);
const show = (name, run) => {
  try {
    say(name, JSON.stringify(run(), (k, v) => (v === undefined ? "undef" : v)));
  } catch (e) {
    say(name, e.constructor.name + ": " + e.message);
  }
};
const where = (e) => e.stack.split("\n").slice(1, 3).map((l) => l.trim().replace(/ \(?\/.*$/, "")).join(" | ");
const log = (a, method, extra, init) => {
  const seen = [];
  const cb = function (...args) {
    const at = args.length === 4 ? args.slice(1, 3) : args.slice(0, 2);
    seen.push(at);
    if (extra) extra(a, at[1]);
    return args.length === 4 ? args[0] + "," + args[1] : false;
  };
  const got = init.length ? a[method](cb, init[0]) : a[method](cb);
  return [got, seen, a.length];
};
const methods = [["reduceRight", ["s"]], ["reduceRight", []], ["findLast", []], ["findLastIndex", []]];
const arrays = {
  plain: () => [1, 2, 3, 4],
  empty: () => [],
  one: () => [7],
  holes: () => [, 2, , 4, ,],
  allHoles: () => [, , ,],
  undef: () => [undefined, 1, undefined],
};
const changes = {
  none: null,
  shrink: (a, i) => { if (i === 3) a.length = 1; },
  grow: (a, i) => { if (a.length < 8) a.push(9); },
  drop: (a, i) => { delete a[i - 1]; },
  write: (a, i) => { if (i > 0) a[i - 1] = "w" + i; },
  getter: (a, i) => { if (i === 3) Object.defineProperty(a, 1, { get: () => "got", configurable: true }); },
  pop: (a) => { a.pop(); },
};
for (const [method, init] of methods) {
  for (const [an, make] of Object.entries(arrays)) {
    for (const [cn, change] of Object.entries(changes)) {
      show([method, init.length, an, cn].join(" "), () => log(make(), method, change, init));
    }
  }
}

// Elements from the prototypes.
Array.prototype[1] = "proto1";
for (const [method, init] of methods) {
  for (const an of ["holes", "allHoles", "plain"]) {
    show("proto " + method + " " + init.length + " " + an, () => log(arrays[an](), method, null, init));
    show("proto shrink " + method + " " + init.length + " " + an, () => log(arrays[an](), method, changes.shrink, init));
  }
}
delete Array.prototype[1];
// Printed once the prototype is clean again: console.log itself reads index 2.
const set = function (value) { Object.defineProperty(this, 2, { value, writable: true, enumerable: true, configurable: true }); };
const withGetter = (get) => {
  let lines = "";
  Object.defineProperty(Object.prototype, 2, { configurable: true, get, set });
  for (const [method, init] of methods) {
    try {
      lines += `objproto ${method} ${init.length} ${JSON.stringify(log([0, , ,], method, null, init))}\n`;
    } catch (e) {
      lines += `objproto ${method} ${init.length} ${e.constructor.name}: ${e.message}\n`;
    }
    delete Object.prototype[2];
    Object.defineProperty(Object.prototype, 2, { configurable: true, get, set });
  }
  delete Object.prototype[2];
  console.log(lines.trimEnd());
};
withGetter(function () { return "object2:" + this.length; });
withGetter(() => { throw new RangeError("getter"); });

// What a find gives.
show("findLast value", () => [[1, 2, 3, 2].findLast((x) => x === 2), [1, 2, 3, 2].findLastIndex((x) => x === 2)]);
show("findLast none", () => [[1].findLast(() => 0), [1].findLastIndex(() => ""), [].findLast(() => 1), [].findLastIndex(() => 1)]);
show("findLast truthy", () => [[1, 2].findLast(() => ({})), [1, 2].findLastIndex(() => "x"), [1, 2].findLast(() => 1n), [1, 2].findLast(() => NaN)]);
show("findLast item kept", () => { const a = [1, 2]; return a.findLast((x, i) => { a[i] = 50; return true; }); });

// Arguments, this and the array passed.
show("thisArg", () => { const t = { k: 1 }; const out = []; [1].findLast(function () { out.push(this === t); }, t); [1].findLastIndex(function () { out.push(this); }, "s"); [1].findLast(function () { out.push(this); }); [1].reduceRight(function () { out.push(this); }, 0); return out; });
show("same array", () => { const a = [1, 2]; return [a.findLast((x, i, all) => all !== a), a.reduceRight((n, x, i, all) => n + (all === a), 0)]; });
show("argument count", () => [[1].findLast(function () { return arguments.length === 3; }), [1].reduceRight(function () { return arguments.length; }, 0), [1, 2].reduceRight(function () { return arguments.length; })]);
show("rest", () => [1, 2].reduceRight((...all) => all.length, 0));
show("initial undefined", () => [1, 2].reduceRight((n, x) => String(n) + x, undefined));
show("acc kinds", () => [1, 2, 3].reduceRight((acc, x) => [acc, x], null));
show("built-in callback", () => [[1, 2].findLast(Boolean), [0, 1, 0].findLastIndex(Number), ["a"].reduceRight(String.prototype.concat.call.bind(String.prototype.concat), "z")]);
show("max", () => [3, 1, 2].reduceRight(Math.max, 0));
show("bound", () => [1, 2].findLast(function (x) { return x === this.v; }.bind({ v: 1 })));
show("class as callback", () => [1].findLast(class A {}));
show("proxy callback", () => [1, 2].findLast(new Proxy((x) => x === 1, {})));
show("async callback", () => [1, 2].findLastIndex(async () => false));
show("generator callback", () => [1, 2].findLast(function* () {}));
show("closure", () => { let n = 0; [1, 2, 3].reduceRight((a, x) => { n = n * 10 + x; return a; }, 0); return n; });
show("nested", () => [[1, 2], [3, 4]].reduceRight((a, row) => a + row.findLast((x) => x % 2) * 10 + row.reduceRight((s, x) => s + x, 0), 0));
show("long", () => { const a = Array.from({ length: 5000 }, (_, i) => i); return [a.reduceRight((s, x) => s + x, 0), a.findLast((x) => x === 3), a.findLastIndex((x) => x < 0)]; });
show("deep", () => { const down = (n) => (n === 0 ? 0 : [n].reduceRight((s) => s + down(n - 1), 0)); return down(500); });
show("endless", () => { const down = () => [1].findLast(down); try { down(); } catch (e) { return e.constructor.name; } });

// Errors.
for (const method of ["reduceRight", "findLast", "findLastIndex"]) {
  show("not callable " + method, () => [1][method](5));
  show("not callable empty " + method, () => [][method]());
  show("null receiver " + method, () => Array.prototype[method].call(null, () => 1));
  show("array-like " + method, () => Array.prototype[method].call({ length: 3, 0: "a", 2: "c" }, (x, y) => (method === "reduceRight" ? x + y : false), "-"));
  show("thrown " + method, () => [1, 2, 3][method](() => { throw new SyntaxError("in " + method); }, 0));
  try { [1, 2][method](function cb() { throw new Error("x"); }, 0); } catch (e) { say("stack " + method, where(e)); }
  try { [1, 2][method](function cb(a) { if (a === 1 || arguments[1] === 1) throw new Error("x"); }, 0); } catch (e) { say("stack second " + method, where(e)); }
}
show("reduceRight empty", () => [].reduceRight((a) => a));
show("reduceRight holes only", () => [, ,].reduceRight((a) => a));
show("empty with initial", () => [].reduceRight(() => 1, "i"));
show("caught inside", () => [1, 2, 3].reduceRight((s, x) => { try { if (x === 2) throw 0; return s + x; } catch { return s; } }, 0));
show("generator body", () => { function* g() { yield [1, 2].findLast((x) => x === 1); yield [1, 2].reduceRight((a, x) => a + x, ""); } return [...g()]; });

// Frozen, subclass, patched.
show("frozen", () => Object.freeze([1, 2]).reduceRight((a, x) => a + x, ""));
show("subclass", () => { class L extends Array {} const l = L.of(1, 2); return [l.findLast((x) => x), l.findLastIndex((x) => x), l.reduceRight((a, x) => a + x, 0)]; });
const original = Array.prototype.findLast;
Array.prototype.findLast = function () { return "patched"; };
show("patched", () => [1].findLast(() => true));
Array.prototype.findLast = original;
show("restored", () => [1].findLast(() => true));
show("name and length", () => ["reduceRight", "findLast", "findLastIndex"].map((n) => [Array.prototype[n].name, Array.prototype[n].length]));
