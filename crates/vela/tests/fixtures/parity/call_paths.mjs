// Calls of JavaScript and of the VM's own functions by every route, from the entry file;
// `call_paths.cjs` is the same code in a file of its own program.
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

// One call site that meets a method before, while and after a program replaces it.
const replaced = (proto, name, receiver, args) => {
  const seen = [];
  const original = proto[name];
  for (let i = 0; i < 9; i++) {
    if (i === 3) proto[name] = function (...given) { return "mine" + given.length + (this.length ?? ""); };
    if (i === 6) proto[name] = original;
    seen.push(String(receiver()[name](...args)));
  }
  return seen.join(" ");
};
for (const [name, args] of [["slice", [1]], ["indexOf", ["b"]], ["includes", ["b"]], ["charCodeAt", [1]], ["startsWith", ["a"]], ["split", [""]]]) {
  line("string " + name, () => replaced(String.prototype, name, () => "abcd", args));
}
for (const [name, args] of [["slice", [1]], ["indexOf", [2]], ["includes", [2]], ["join", ["-"]], ["push", [4]], ["pop", []], ["map", [(x) => x + 1]]]) {
  line("array " + name, () => replaced(Array.prototype, name, () => [1, 2, 3], args));
}
const sites = {
  slice: (x) => x.slice(1), indexOf: (x) => x.indexOf("b"), push: (x) => x.push(1), pop: (x) => x.pop(),
  join: (x) => x.join("+"), includes: (x) => x.includes("b"), isArray: (x) => Array.isArray(x),
  has: (x) => x.hasOwnProperty("length"), text: (x) => x.toString(),
};
line("one site, many receivers", () => {
  class Own extends Array { slice() { return "own"; } push() { return "own push"; } }
  const tagged = ["a", "b"];
  tagged.slice = () => "tagged";
  const plain = { slice: () => "plain", indexOf: () => "plain", push: () => "plain", join: () => "plain" };
  const own = new Own();
  return ["slice", "indexOf", "push", "join"].map((name) => {
    const site = sites[name];
    const each = [["a", "b"], "abc", tagged, plain, own, ["b"], "b", new Uint8Array([1, 2]), 5];
    return each.map((value) => { try { return String(site(value)); } catch (error) { return error.name; } }).join(",");
  });
});
line("patched inside a callback", () => {
  const original = Array.prototype.push;
  const made = [];
  try {
    return [1, 2, 3].map((x) => {
      if (x === 2) Array.prototype.push = function () { return "patched"; };
      return [].push(x);
    }).concat([[3, 1, 2].sort().length, [1, [2, [3]]].flat(Infinity).length, Object.entries({ a: 1 }).length]);
  } finally {
    Array.prototype.push = original;
  }
});
line("deleted method", () => {
  const original = String.prototype.startsWith;
  const call = (text) => { try { return text.startsWith("a"); } catch (error) { return error.name; } };
  const seen = [call("ab"), call("ab")];
  delete String.prototype.startsWith;
  seen.push(call("ab"));
  Object.defineProperty(String.prototype, "startsWith", { value: original, writable: true, configurable: true });
  seen.push(call("ab"));
  return seen;
});
line("getter for a method", () => {
  let reads = 0;
  Object.defineProperty(String.prototype, "shout", { configurable: true, get() { reads++; return function (end) { return this + end; }; } });
  const seen = [];
  for (let i = 0; i < 3; i++) seen.push("hey".shout("!" + i));
  delete String.prototype.shout;
  return [...seen, reads];
});

// `f.call` and the like move the arguments along.
const { hasOwnProperty } = Object.prototype;
const { call } = Function.prototype;
function show(...args) { return [this === undefined ? "none" : typeof this, args.length, ...args]; }
line("call", () => [
  hasOwnProperty.call({ a: 1 }, "a"), hasOwnProperty.call({ a: 1 }, "b"), hasOwnProperty.call([1], 0),
  Array.prototype.slice.call([1, 2, 3], 1), Array.prototype.slice.call({ length: 2, 0: "x", 1: "y" }, 1),
  Array.prototype.slice.call("abc", 1), String.prototype.slice.call("abc", 1), String.prototype.slice.call(12345, 1),
  Array.prototype.map.call([1, 2], (x) => x * 2), Array.prototype.map.call("ab", (x) => x + x),
  show.call(1, 2, 3), show.call("a"), call.call(show, "t", 1, 2), call.call(call, show, "u", 3), show.apply("v", [4, 5]),
  show.bind("w", 6)(7), Math.max.call(null, 1, 5, 3),
]);
line("call of nothing", () => call.call(undefined));
line("call of an object", () => call.call({}, 1));
line("hasOwnProperty of null", () => hasOwnProperty.call(null, "a"));
line("Map get of an object", () => Map.prototype.get.call({}, 1));
line("Set has of a Map", () => Set.prototype.has.call(new Map(), 1));
line("failing argument", () => "abc".indexOf({ toString() { throw new RangeError("no"); } }));
line("symbol argument", () => "abc".indexOf(Symbol("x")));
line("frozen push", () => Object.freeze([1]).push(2));
line("failure is not kept", () => {
  const seen = [];
  for (let i = 0; i < 4; i++) {
    try { seen.push((i % 2 ? Object.freeze([1]) : [1, 2]).pop()); } catch (error) { seen.push(error.name); }
  }
  return seen;
});

// Parameters, what was not given, the rest, locals and captured variables in one frame.
function frame(a, b = a + 1, { c, d = b } = { c: 9 }, ...rest) {
  let local = a + b;
  const captured = [local, c, d];
  const add = (n) => { local += n; captured.push(local); return local; };
  add(1); add(rest.length);
  return [a, b, c, d, rest, local, captured, arguments.length];
}
line("frames", () => [frame(1), frame(1, 2), frame(1, undefined, { c: 3 }), frame(1, 2, { c: 3, d: 4 }, 5, 6, 7), frame(...[1, 2, { c: 0 }, 8])]);
line("more and fewer arguments", () => {
  const two = (a, b) => [a, b];
  const none = () => "none";
  const args = Array.from({ length: 300 }, (_, i) => i);
  const last = (...all) => all[all.length - 1];
  return [two(), two(1), two(1, 2, 3), none(1, 2, 3), last(...args), Math.max(...args), [].push(...args), String.fromCharCode(...args.slice(65, 70))];
});
line("captured parameters", () => {
  const made = [];
  function make(a, b) { made.push(() => [a, b], (x) => { a = x; b += x; }); }
  make(1, 2); make(3, 4);
  made[1](10);
  return [made[0](), made[2]()];
});
line("generator frame", () => {
  function* walk(a, ...rest) { let sum = a; for (const x of rest) { const got = yield sum; sum += x + (got ?? 0); } return sum; }
  const it = walk(1, 2, 3);
  return [it.next(), it.next(10), it.next(20), it.next()];
});
line("deep recursion of both", () => {
  const nest = (n) => (n === 0 ? [0] : [n].map(() => nest(n - 1))[0].concat(n));
  return nest(60).length;
});
line("before its declaration", () => {
  const read = (first) => { const inner = () => later; const early = first ? inner() : 1; let later = 2; return early + later; };
  return [read(false), (() => { try { read(true); } catch (error) { return error.name; } })()];
});
line("new.target", () => {
  function Made(...args) { return [new.target === Made, args.length]; }
  return [Made(1, 2), new Made(1), Reflect.construct(Made, [1, 2, 3]), Made.call({}, 1)];
});

// Property keys by value, across many strings.
line("keys", () => {
  const object = {};
  let hits = 0;
  for (let i = 0; i < 3000; i++) object["key" + (i % 700)] = i;
  for (let i = 0; i < 3000; i++) if (object.hasOwnProperty("key" + i)) hits++;
  return [hits, Object.keys(object).length, object.key5, object["key" + 699], hasOwnProperty.call(object, "key" + 700)];
});
line("collections", () => {
  const map = new Map([[NaN, "nan"], [0, "zero"], ["a", 1]]);
  const set = new Set();
  for (let i = 0; i < 500; i++) { map.set("k" + i, i); set.add(i % 50); }
  map.delete("k3");
  return [map.get(NaN), map.get(-0), map.get("k499"), map.has("k3"), map.get("k3") === undefined, map.size, set.size, [...map.keys()].slice(0, 5)];
});
// A primitive receiver is wrapped, and the callback is given the wrapper.
line("array methods of a string", () => {
  const same = (x) => x;
  const given = { indexOf: ["b"], includes: ["b"], lastIndexOf: ["b"], slice: [1], concat: ["z"], map: [same], filter: [same], some: [same], every: [same], find: [same], findIndex: [same], findLast: [same], findLastIndex: [same], flatMap: [same], reduce: [(a, b) => a + b], reduceRight: [(a, b) => a + b], join: ["-"], at: [1] };
  return Object.keys(given).map((name) => Array.prototype[name].call("abc", ...given[name]));
});
line("what the callback is given", () => ["map", "filter", "forEach", "some", "every", "find", "findIndex", "findLast", "findLastIndex", "flatMap", "reduce", "reduceRight"].map((name) => {
  const seen = [];
  Array.prototype[name].call("ab", (...args) => { seen.push(typeof args.at(-1), args.at(-1).length); return false; });
  return seen;
}));
line("array methods of other values", () => ["map", "forEach", "find", "reduce", "slice", "indexOf", "lastIndexOf"].map((name) => [null, undefined, 5, true].map((value) => {
  try { return Array.prototype[name].call(value, (x) => x); } catch (error) { return error.name; }
})));
out.join("\n");
