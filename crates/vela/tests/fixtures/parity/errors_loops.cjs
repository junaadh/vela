"use strict";
const lines = [];
const say = (name, value) => lines.push(name + " " + value);
const run = (name, f) => {
  try { say(name, JSON.stringify(f(), (k, v) => (v === undefined ? "undef" : v))); } catch (e) { say(name, e.constructor.name + ": " + e.message); }
};
const frames = (e, n = 3) => String(e.stack).split("\n").slice(0, n + 1).map((l) => l.trim().replace(/ \(?\/.*\/([^/]*):(\d+):(\d+)\)?$/, " $2:$3").replace(/^at \/.*:(\d+):(\d+)$/, "at $1:$2"));
const ours = (e) => frames(e, 2);
const shape = (e) => [Reflect.ownKeys(e).map(String), Reflect.ownKeys(e).map((k) => { const d = Object.getOwnPropertyDescriptor(e, k); return [d.enumerable, d.configurable, d.writable === undefined ? "a" : d.writable]; })];

function thrower(msg) { throw new Error(msg); }
run("caught loop", () => { let last; for (let i = 0; i < 200; i++) { try { thrower("x" + i); } catch (e) { last = e; } } return [last.message, ours(last)]; });
run("own properties", () => [shape(new Error("m")), shape(new Error()), shape(new TypeError("t", { cause: 1 })), shape(new RangeError(undefined, { cause: undefined }))]);
run("errors.length", () => [Error.length, TypeError.length, AggregateError.length]);
run("cause forms", () => [new Error("m", { cause: null }).cause, "cause" in new Error("m", {}), "cause" in new Error("m", undefined), "cause" in new Error("m", 5), "cause" in new Error("m", "cause"), new Error("m", Object.create({ cause: "inherited" })).cause, new Error("m", Object.assign(() => 0, { cause: 2 })).cause, "cause" in new Error("m", { cause: 1 }, "extra")]);
run("message kinds", () => [new Error(1).message, new Error(null).message, "message" in Object.getOwnPropertyDescriptors(new Error(undefined)), Object.hasOwn(new Error(undefined), "message")]);
run("order of conversion", () => { const log = []; new Error({ toString() { log.push("message"); return "m"; } }, { get cause() { log.push("cause"); return 1; } }); return log; });
run("without new", () => { const e = Error("plain"); return [e instanceof Error, e.message, ours(e)]; });
run("subclass", () => { class A extends Error { extra = 1; constructor(m) { super(m); this.name = "A"; } } class B extends A {} const make = () => new B("sub"); const e = make(); return [shape(e)[0], e.name, ours(e)]; });
run("subclass of TypeError", () => { class T extends TypeError {} const make = () => new T("tt"); return ours(make()); });
run("Reflect.construct", () => { class X {} const e = Reflect.construct(Error, ["r"], X); return [Object.getPrototypeOf(e) === X.prototype, shape(e)[0], typeof e.stack]; });
run("header read late", () => { const e = new Error("before"); e.message = "after"; e.name = "Late"; return frames(e, 0); });
run("set stack", () => { const e = new Error("s"); e.stack = 5; return [e.stack, shape(e)[0]]; });
run("isError", () => [Error.isError(new Error()), Error.isError({ __proto__: Error.prototype })]);
run("limit 0", () => { const old = Error.stackTraceLimit; Error.stackTraceLimit = 0; const e = new Error("z"); Error.stackTraceLimit = old; return [e.stack, shape(e)[0]]; });
run("limit 1", () => { const old = Error.stackTraceLimit; Error.stackTraceLimit = 1; const e = new Error("one"); Error.stackTraceLimit = old; return ours(e); });
run("limit deleted", () => { const old = Error.stackTraceLimit; delete Error.stackTraceLimit; const e = new Error("none"); Error.stackTraceLimit = old; return [e.stack === undefined, shape(e)[0]]; });
run("limit accessor", () => { const old = Object.getOwnPropertyDescriptor(Error, "stackTraceLimit"); let reads = 0; Object.defineProperty(Error, "stackTraceLimit", { configurable: true, get() { reads++; return 5; } }); const e = new Error("acc"); Object.defineProperty(Error, "stackTraceLimit", old); return [e.stack === undefined, reads]; });
run("prepareStackTrace", () => { Error.prepareStackTrace = (e, sites) => sites.slice(0, 2).map((s) => [s.getTypeName(), s.getFunctionName(), s.getMethodName(), s.getLineNumber(), s.getColumnNumber(), s.isToplevel(), s.isConstructor()]); const holder = { method() { return new Error("p"); } }; const out = holder.method().stack; delete Error.prepareStackTrace; return out; });
run("captureStackTrace", () => { const t = {}; const f = () => { Error.captureStackTrace(t, f); }; const g = () => f(); g(); return [Object.keys(t), frames(t, 1)]; });

// Method names found on the receiver.
const holder = { plain() { return new Error("a"); }, two: null };
holder.alias = holder.plain;
run("two names", () => ours(holder.plain()));
const single = { real: function named() { return new Error("b"); } };
run("as", () => ours(single.real()));
class K { m() { return new Error("k"); } static s() { return new Error("s"); } }
run("class method", () => [ours(new K().m()), ours(K.s())]);
const deep = Object.create(Object.create({ up() { return new Error("u"); } }));
run("inherited method", () => ours(deep.up()));
const many = {}; for (let i = 0; i < 40; i++) many["k" + i] = i; many.late = function () { return new Error("w"); };
run("wide receiver", () => ours(many.late()));
module.exports.exported = function () { return new Error("exp"); };
run("exports method", () => ours(module.exports.exported()));
const top = new Error("top"); say("top", frames(top, 1).join(" | "));

// Loops that run out, and end early.
const kinds = ["forEach", "map", "filter", "some", "every", "find", "findIndex", "findLast", "findLastIndex", "reduce", "reduceRight", "flatMap"];
const inputs = { empty: [], one: [1], four: [1, 2, 3, 4], holes: [, 1, , 2, ,], tailHole: [1, 2, ,] };
for (const kind of kinds) {
  for (const [name, input] of Object.entries(inputs)) {
    for (const [ans, give] of [["no", () => false], ["yes", () => true], ["index", (a, b) => b], ["array", (a) => [a, a]]]) {
      run(kind + " " + name + " " + ans, () => {
        let out;
        for (let round = 0; round < 3; round++) {
          const seen = [];
          const cb = (a, b, c) => { seen.push(a, b); return give(a, b, c); };
          const got = kind.startsWith("reduce") ? input.slice()[kind](cb, "i") : input.slice()[kind](cb);
          out = [got, seen];
        }
        return out;
      });
    }
  }
}
run("change on last", () => { const a = [1, 2, 3]; const m = a.map((x, i) => { if (i === 2) a.length = 0; return x; }); const b = [1, 2, 3]; const f = b.forEach((x) => b.push(x)); return [m, a, f, b]; });
run("shrink before end", () => { const a = [1, 2, 3, 4]; return a.map((x, i) => { if (i === 1) a.length = 2; return x; }); });
run("filter grows", () => Array.from({ length: 100 }, (_, i) => i).filter(() => true).length);
run("nested", () => [[1, 2], [3]].map((row) => row.map((x) => [x].map((y) => y * 2)[0])));
run("in generator", () => { function* g() { const a = [1, 2].map((x) => x + 1); yield a; [3].forEach(() => {}); yield [4].map((x) => x); } return [...g()]; });
run("throw on last", () => [1, 2].forEach((x) => { if (x === 2) thrower("last"); }));
run("in a loop result", () => { let t = 0; for (let i = 0; i < 100; i++) t += [1, 2, 3, 4].map((x) => x * i).reduce((s, x) => s + x, 0) + [1].filter((x) => x).length; return t; });
try { [1].map(() => { throw new Error("in map"); }); } catch (e) { say("stack map", frames(e, 2).join(" | ")); }
try { [1].forEach(() => { throw new Error("in forEach"); }); } catch (e) { say("stack forEach", frames(e, 2).join(" | ")); }
module.exports = lines.join("\n");
