// Async stack traces (`at async f`), as V8 writes them; directories cut from paths.
const out = [];
const strip = (stack) =>
  stack
    .split("\n")
    .map((line) => {
      const slash = line.lastIndexOf("/");
      if (slash < 0) return line;
      const open = line.indexOf("(");
      const at = line.indexOf("at ") + 3 + (line.indexOf("at async ") >= 0 ? 6 : 0);
      const start = open >= 0 && open < slash ? open + 1 : at;
      return line.slice(0, start) + line.slice(slash + 1);
    })
    .join("\n");
const record = (label) => (stack) => out.push(label + " " + strip(stack));

async function leaf(n) { await null; if (n) throw new Error("boom"); return 1; }
async function mid() { const v = await leaf(1); return v; }
async function top() { try { await mid(); } catch (e) { return e.stack; } }
function syncOuter() { return top(); }

syncOuter().then((s) => { record("")(s); });
const arrow = async () => { await null; return new Error("arrow").stack; };
async function viaArrow() { return await arrow(); }
viaArrow().then((s) => record("")(s));
class K { async m() { await null; throw new Error("meth"); } static async s(k) { await k.m(); } }
K.s(new K()).catch((e) => record("")(e.stack));
async function* gen() { await null; yield new Error("gen").stack; }
async function useGen() { for await (const s of gen()) return s; }
useGen().then((s) => record("")(s));
async function all() { await Promise.all([leaf(1)]); }
all().catch((e) => record("")(e.stack));


const tick = () => new Promise((r) => setTimeout(r, 0));
async function thrower() { await tick(); throw new Error("t"); }
async function retDirect() { return thrower(); }
async function awaitsRet() { await retDirect(); }
awaitsRet().catch((e) => record("ret ")(e.stack));
async function inThen() { return await Promise.resolve(1).then(() => { throw new Error("inthen"); }); }
async function outerThen() { await inThen(); }
outerThen().catch((e) => record("inThen ")(e.stack));
function helper() { return new Error("helper").stack; }
async function callsHelper() { await null; return helper(); }
async function outerHelper() { return await callsHelper(); }
outerHelper().then((s) => record("helper ")(s));
async function settledLeaf() { await null; throw new Error("settled"); }
async function viaSettled() { const [r] = await Promise.allSettled([settledLeaf()]); return r.reason.stack; }
viaSettled().then((s) => record("allSettled ")(s));
async function anyLeaf() { await null; throw new Error("any"); }
async function viaAny() { try { await Promise.any([anyLeaf()]); } catch (e) { return e.errors[0].stack; } }
viaAny().then((s) => record("any ")(s));
async function* agen() { await null; throw new Error("agen"); }
async function nextDirect() { const g = agen(); await g.next(); }
nextDirect().catch((e) => record("agenNext ")(e.stack));
async function twoAwaiters() { await null; throw new Error("two"); }
const shared = twoAwaiters();
(async function a1() { await shared; })().catch((e) => record("two ")(e.stack));
(async function a2() { await shared; })().catch(() => {});
async function rec(n) { if (n === 0) { await null; throw new Error("deep"); } await rec(n - 1); }
rec(12).catch((e) => record("deep ")(e.stack));
class C { static async make() { await null; return new C().fail(); } fail() { throw new Error("cls"); } }
(async () => { await C.make(); })().catch((e) => record("cls ")(e.stack));
module.exports = out;
