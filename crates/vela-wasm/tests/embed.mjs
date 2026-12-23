// Runs dist/vela.wasm as a page or a worker does: `node tests/embed.mjs [file]`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const file = process.argv[2] ?? new URL("../dist/vela.wasm", import.meta.url);
let vela;
let at = performance.now();
const took = (what) => {
  const now = performance.now();
  console.log(`${what}: ${(now - at).toFixed(1)} ms${vela ? `, ${vela.memory.buffer.byteLength >> 20} MB` : ""}`);
  at = performance.now();
};
const module = new WebAssembly.Module(readFileSync(file));
assert.deepEqual([...new Set(WebAssembly.Module.imports(module).map((i) => `${i.module}.${i.name}`))].sort(), [
  "env.vela_now", "env.vela_random", "env.vela_wall",
]);
took("compile module");
const instantiate = () => {
  vela = new WebAssembly.Instance(module, {
    env: { vela_now: () => performance.now(), vela_wall: () => Date.now(), vela_random: () => Math.random() },
  }).exports;
};
instantiate();

const put = (text) => {
  const bytes = new TextEncoder().encode(text);
  const ptr = vela.vela_alloc(bytes.length);
  assert.notEqual(ptr, 0);
  new Uint8Array(vela.memory.buffer, ptr, bytes.length).set(bytes);
  return [ptr, bytes.length];
};
const withTexts = (texts, f) => {
  const held = texts.map(put);
  try {
    return f(...held.flat());
  } finally {
    for (const [ptr, len] of held) vela.vela_dealloc(ptr, len);
  }
};
const create = (config) => withTexts([JSON.stringify(config)], (p, n) => vela.vela_new(p, n));
const out = (handle, len) => JSON.parse(new TextDecoder().decode(new Uint8Array(vela.memory.buffer, vela.vela_out_ptr(handle) >>> 0, len)));
const run = (h, source, input = null) =>
  withTexts([source, JSON.stringify(input)], (s, sn, i, n) => out(h, vela.vela_run(h, s, sn, i, n)));
const dispatch = (h, id, args = [], input = null) =>
  withTexts([JSON.stringify(input), JSON.stringify(args)], (i, n, a, an) => out(h, vela.vela_dispatch(h, id, i, n, a, an)));
const inspect = (h, source, view) => withTexts([source], (s, n) => out(h, vela.vela_inspect(h, s, n, view)));

assert.equal(withTexts(["{"], (p, n) => vela.vela_new(p, n)), 0);
const site = `import { emit, input } from "vela:host";
export const sleep = (ms: number) => new Promise<void>((done) => emit("time.after", ms, done));
export function onKey(key: string, run: (key: string) => void): void { emit("keys.bind", key, run); }
export const visits = (): number => (input() as { visits: number }).visits;`;
const h = create({ modules: { site }, limits: { steps: 5_000_000, heapBytes: 32 << 20 } });
assert.notEqual(h, 0);
took("new");

const first = run(h, `import { sleep, onKey, visits } from "site";
console.log("hi", [1, 2, 3].map((n) => n * 2), visits());
onKey("k", (key) => console.log("key", key, visits()));
await sleep(500);
console.log("later");`, { visits: 7 });
took("first run");
assert.deepEqual(first, { outcome: "ok", report: "", effects: [
  { fn: "console.log", args: ["hi [ 2, 4, 6 ] 7"] },
  { fn: "keys.bind", args: ["k"], callback: 1 },
  { fn: "time.after", args: [500], callback: 2 },
] });
assert.deepEqual(dispatch(h, 1, ["k"], { visits: 8 }).effects, [{ fn: "console.log", args: ["key k 8"] }]);
assert.deepEqual(dispatch(h, 2), { outcome: "ok", report: "", effects: [{ fn: "console.log", args: ["later"] }] });
took("two calls");
vela.vela_release(h, 1);
assert.equal(dispatch(h, 1).outcome, "stale");

const faults = {
  "for (;;) {}": /step limit/,
  "const f = (): number => 1 + f(); f();": /call depth/,
  "const deep: any = []; let d = deep; for (let i = 0; i < 1e5; i++) { d[0] = []; d = d[0]; } JSON.stringify(deep);": /./,
  "const a: unknown[] = []; for (;;) a.push(new Array(1000).fill(1));": /./,
  "'x'.repeat(2 ** 28).length;": /./,
  "new ArrayBuffer(2 ** 30).byteLength;": /./,
  "let t = 'x'; for (;;) t += t + '!';": /./,
  "const m = new Map(); for (let i = 0; ; i++) m.set(i, String(i) + 'key');": /./,
  "throw new TypeError('bad thing');": /bad thing/,
  "Promise.reject(new Error('nobody'));": /nobody/,
  "null!.x;": /null/,
};
for (const [source, report] of Object.entries(faults)) {
  const result = run(h, source);
  assert.equal(result.outcome, "fault", `${source}: ${JSON.stringify(result)}`);
  assert.match(result.report, report);
  assert.equal(run(h, "console.log('fine')").effects[0].args[0], "fine");
  took(source.slice(0, 40));
}
assert.equal(run(h, "const = 1").outcome, "compile");
assert.equal(run(h, "import 'site/none'").outcome, "compile");
took("compile errors");

const source = "import { visits } from 'site'; function twice(n: number) { return n * 2; } console.log(twice(visits()));";
for (const view of [0, 1, 2]) {
  const { ok, text } = inspect(h, source, view);
  assert.ok(ok);
  assert.equal(text.includes("twice"), view !== 2);
  assert.ok(!text.includes("keys.bind"));
}
assert.equal(inspect(h, "const = 1", 0).ok, false);
took("three views");

const kinds = run(h, `console.log(new Date(0).toISOString(), Math.random() < 1, "b".localeCompare("á"), /(?<a>\\d+)/u.exec("x12")!.groups!.a, 2n ** 70n, "é".normalize("NFD").length, new Uint8Array(2).length, Date.now() > 1.7e12);`);
assert.deepEqual(kinds.effects[0], { fn: "console.log", args: ["1970-01-01T00:00:00.000Z true 1 12 1180591620717411303424n 2 2 true"] });
const loop = run(h, "let s = 0; for (let i = 0; i < 1_000_000; i++) s += i; console.log(s)");
assert.equal(loop.effects[0].args[0], "499999500000");
took("a loop of 1,000,000");
const pages = create({ modules: {
  "react/jsx-runtime": "export const jsx = (type: any, props: any) => ({ type, ...props }); export const jsxs = jsx;",
  "./Page.tsx": "export const Page = ({ name }: { name: string }) => <h1 id='t'>{name}</h1>;",
} });
assert.deepEqual(run(pages, "import { Page } from './Page.tsx'; console.log(Page({ name: 'x' }));").effects[0].args, ["{ type: 'h1', id: 't', children: 'x' }"]);
vela.vela_free(pages);
took("a TSX module");
const work = run(h, `const xs = Array.from({ length: 20_000 }, (_, i) => ({ k: "k" + (i % 97), v: i }));
const by = new Map<string, number>(); for (const { k, v } of xs) by.set(k, (by.get(k) ?? 0) + v);
console.log(xs.map((x) => x.v).filter((v) => v % 3 === 0).reduce((a, b) => a + b, 0), by.size, xs.sort((a, b) => b.v - a.v)[0].v);`);
assert.deepEqual(work.effects[0].args, ["66663333 97 19999"]);
took("objects, a Map and a sort");
for (let i = 0; i < 50; i++) run(h, "console.log([1,2,3].map(String))");
took("50 runs");
const memory = vela.memory.buffer.byteLength;
for (let i = 0; i < 200; i++) run(h, "const a = Array.from({ length: 1000 }, (_, i) => ({ i })); console.log(a.length)");
took("200 runs");
console.log(`memory: ${memory >> 20} MB, then ${vela.memory.buffer.byteLength >> 20} MB`);
vela.vela_free(h);

// Code nested deeper than the host's own stack goes throws. That instance is lost, not the module.
const lost = create({});
assert.throws(() => run(lost, "(".repeat(20_000) + "1" + ")".repeat(20_000)), RangeError);
instantiate();
assert.equal(run(create({}), "console.log('back')").effects[0].args[0], "back");
took("a new instance and its first run");
console.log("ok");
