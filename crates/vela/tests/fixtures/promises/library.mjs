const log = [];
const L = (s) => () => log.push(s);
// Tick counts: resolving with a promise takes two extra ticks, a thenable one.
const a = Promise.resolve(1);
new Promise((r) => r(a)).then(L("resolved-with-promise"));
a.then(L("t1")).then(L("t2")).then(L("t3")).then(L("t4"));
new Promise((r) => r({ then(f) { log.push("thenable-then-called"); f(5); } })).then((v) => log.push("thenable " + v));
Promise.resolve().then(() => a).then(L("returned-promise"));
// finally passes values through and waits for its own result.
Promise.resolve(7).finally(() => { log.push("finally1"); }).then((v) => log.push("after-finally " + v));
Promise.reject(new Error("e")).finally(() => 3).catch((e) => log.push("finally-rethrew " + e.message));
Promise.resolve(1).finally(() => { throw "fx"; }).catch((e) => log.push("finally-threw " + e));
// Combinators.
Promise.all([1, Promise.resolve(2), { then(f) { f(3); } }]).then((v) => log.push("all " + v));
Promise.all([Promise.reject("no"), 2]).catch((e) => log.push("all-rej " + e));
Promise.all([]).then((v) => log.push("all-empty " + v.length));
Promise.allSettled([1, Promise.reject("x")]).then((v) => log.push("settled " + v.map((s) => s.status + ":" + (s.value ?? s.reason)).join("/")));
Promise.any([Promise.reject(1), Promise.resolve(2)]).then((v) => log.push("any " + v));
Promise.any([Promise.reject(1), Promise.reject(2)]).catch((e) => log.push("any-agg " + e.name + " " + e.message + " " + e.errors + " " + Object.keys(e).length + " " + (e instanceof AggregateError) + " " + (e instanceof Error)));
Promise.any([]).catch((e) => log.push("any-empty " + e.errors.length));
Promise.race([new Promise(() => {}), Promise.resolve("fast")]).then((v) => log.push("race " + v));
Promise.all(5).catch((e) => log.push("all5 " + e.message));
function* gen() { yield 1; yield Promise.resolve(2); }
Promise.all(gen()).then((v) => log.push("all-gen " + v));
// Errors.
const t = (name, f) => { try { f(); log.push(name + " ok"); } catch (e) { log.push(name + " " + e.name + ": " + e.message + (e.code ? " " + e.code : "")); } };
t("nonew", () => Promise());
t("noexec", () => new Promise());
t("exec1", () => new Promise(1));
t("execobj", () => new Promise({}));
t("then-bad", () => Promise.prototype.then.call({}, () => {}));
t("resolve-bad", () => Promise.resolve.call(1, 2));
t("reject-bad", () => Promise.reject.call(undefined, 2));
t("finally-bad", () => Promise.prototype.finally.call(1));
t("all-bad", () => Promise.all.call(1, []));
t("qm", () => queueMicrotask(1));
t("tick", () => process.nextTick("s"));
t("tick-obj", () => process.nextTick({}));
class C { constructor(ex) { ex(1, 2); } }
t("cap", () => Promise.resolve.call(C, 1));
// Executor errors and late calls.
new Promise(() => { throw new TypeError("in-exec"); }).catch((e) => log.push("exec-threw " + e.message));
new Promise((res, rej) => { res(1); rej(2); res(3); }).then((v) => log.push("first-wins " + v));
let selfP; selfP = new Promise((r) => queueMicrotask(() => r(selfP)));
selfP.catch((e) => log.push("cycle " + e.message));
const bad = { get then() { throw new Error("getter"); } };
Promise.resolve(bad).catch((e) => log.push("then-getter " + e.message));
// Subclasses and species.
class MyP extends Promise { }
const m = MyP.resolve(4);
log.push("sub " + (m instanceof MyP) + " " + (m.then(() => {}) instanceof MyP) + " " + (MyP.resolve(m) === m) + " " + (Promise.resolve(m) === m));
log.push("species " + (Promise[Symbol.species] === Promise) + " " + (MyP[Symbol.species] === MyP));
// withResolvers and try.
const wr = Promise.withResolvers();
wr.promise.then((v) => log.push("wr " + v));
wr.resolve("ok");
Promise.try((x, y) => x + y, 2, 3).then((v) => log.push("try " + v));
Promise.try(() => { throw "tx"; }).catch((e) => log.push("try-threw " + e));
// Shape.
log.push(Object.getOwnPropertyNames(Promise).sort().join("/"), Object.getOwnPropertyNames(Promise.prototype).sort().join("/"));
log.push([Promise.length, Promise.prototype.then.length, Promise.all.length, Promise.try.length, Promise.prototype.finally.length].join("/"));
log.push(Object.prototype.toString.call(Promise.resolve()), String(Object.prototype.toString.call(process)), typeof queueMicrotask, queueMicrotask.name);
// Ticks with arguments, nested order.
process.nextTick(function (x, y) { log.push("tick-args " + x + y + " " + arguments.length); }, "a", "b");
queueMicrotask(function () { log.push("qm-args " + arguments.length); });
// Handled late (in a later microtask) is still handled.
const late = Promise.reject("late");
Promise.resolve().then(() => {}).then(() => late.catch(() => log.push("late-handled")));
log.push("sync-end");
log;
