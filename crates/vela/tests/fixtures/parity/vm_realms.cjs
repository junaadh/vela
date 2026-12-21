"use strict";
// Functions made in a `vm` context keep it: called by name, from outside, or resumed.
const vm = require("node:vm");
const lines = [];
const context = vm.createContext({ hello: "hi", call: (f) => f(), log: (value) => { lines.push("log " + value); } });
const t = (name, code) => {
  let shown;
  try { shown = JSON.stringify(vm.runInContext(code, context)) ?? "undefined"; } catch (error) { shown = "throws " + error.name; }
  lines.push(name + " => " + shown);
};
t("arrow", "(() => hello)()");
t("by name", "function byName() { return hello; } byName()");
t("nested by name", "function outer() { return inner(); } function inner() { return call(() => hello); } outer()");
t("async", "async function later() { log(hello); call(async () => { log(hello); }); await 1; log(hello); } later(); 1");
t("generator", "function* each() { yield hello; yield call(() => hello); } [...each()].join()");
t("suspended", "var it = each(); it.next().value");
lines.push("resumed outside " + context.it.next().value + " " + typeof hello);
t("generator throws", "function* bad() { try { yield 1; } catch (e) { yield hello + e; } } var b = bad(); b.next(); b.throw('x').value");
t("after", "hello");
t("from outside", "call(() => typeof process)");
context.mine = () => typeof process;
t("outside function", "mine() + typeof process");
const held = "cap";
const bare = () => typeof process;
context.bare = bare;
context.capturing = () => held && typeof process;
context.declared = declared;
function declared() { return bare(); }
for (const name of ["bare", "capturing", "declared"]) {
  t("outside " + name, `[${name}(), (() => ${name}())(), [1].map(${name})[0], typeof process]`);
}
module.exports = lines.join("\n");
