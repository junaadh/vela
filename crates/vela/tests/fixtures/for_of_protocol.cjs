// What for...of reads of an iterator, how often, and what it says of a wrong one.
const make = (next, getter) => ({
  [Symbol.iterator]() {
    const iterator = {};
    if (getter) Object.defineProperty(iterator, "next", { get() { console.log("read next"); return next; } });
    else if (next !== undefined) iterator.next = next;
    return iterator;
  },
});
const attempt = (name, run) => {
  try {
    run();
    console.log(name, "ok");
  } catch (e) {
    console.log(name, e.name + ": " + e.message, e.stack.split("\n").slice(1, 3).map((l) => l.replace(/\(?[^ (]*[\\/]/g, "(")));
  }
};
attempt("no next", () => { for (const x of make()); });
attempt("number", () => { for (const x of make(5)); });
attempt("null", () => { for (const x of make(null)); });
attempt("string", () => { for (const x of make("text")); });
let n = 0;
attempt("getter", () => { for (const x of make(() => ({ done: n++ > 1, value: n }), true)) console.log(x); });
attempt("result number", () => { for (const x of make(() => 1)); });
attempt("result undefined", () => { for (const x of make(() => undefined)); });
attempt("result null", () => { for (const x of make(() => null)); });
attempt("result string", () => { for (const x of make(() => "text")); });
attempt("result symbol", () => { for (const x of make(() => Symbol("s"))); });
attempt("result function", () => { let turn = 0; for (const x of make(() => Object.assign(() => {}, { done: turn++ > 0, value: "f" }))) console.log(x); });
attempt("result array", () => { let turn = 0; for (const x of make(() => Object.assign([], { done: turn++ > 0, value: "a" }))) console.log(x); });
attempt("throws", () => { for (const x of make(function next() { throw new Error("in next"); })); });
attempt("receiver", () => {
  let receiver;
  const iterator = { next(...args) { receiver = this; console.log(args.length); return { done: true }; } };
  for (const x of { [Symbol.iterator]: () => iterator });
  console.log(receiver === iterator);
});
attempt("replaced", () => {
  let turn = 0;
  const iterator = { next() { return { done: turn++ > 1, value: turn }; } };
  for (const x of { [Symbol.iterator]: () => iterator }) {
    console.log(x);
    iterator.next = () => ({ done: true });
  }
});
// A wrong result is not the loop's to close; a throw out of the body is.
attempt("not closed", () => {
  const iterator = { next: () => 1, return() { console.log("closed"); return {}; } };
  for (const x of { [Symbol.iterator]: () => iterator });
});
attempt("closed", () => {
  const iterator = { next: () => ({ done: false, value: 1 }), return() { console.log("closed"); return {}; } };
  for (const x of { [Symbol.iterator]: () => iterator }) throw new Error("body");
});
// A proxy first, before anything read its iterator another way; and one on the chain.
for (let round = 0; round < 2; round++) {
  const proxy = new Proxy([1, 2], {});
  for (const x of proxy) console.log(x);
  const [first] = proxy;
  console.log(first, [...proxy], new Set(proxy).size, Math.max(...proxy));
  const traps = new Proxy({}, { get: (_, key) => (key === Symbol.iterator ? function* () { yield "trap"; } : undefined) });
  for (const x of traps) console.log(x);
  for (const x of Object.create(traps)) console.log(x);
  for (const x of Object.create([3, 4])) console.log(x);
}
for (const map of [new Map([[1, 2], [3, 4]])]) for (const [k, v] of map) console.log(k, v);
for (const c of "a\u{1F600}b") console.log(c);
for (const e of ["x", "y"].entries()) console.log(e);
