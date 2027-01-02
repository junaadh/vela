// A typed array that a loop remembers, detached by what the loop calls, on a late round.
const say = (name, value) => console.log(name, String(value));
const bytes = n => new Uint8Array(n).map((_, i) => i * 7 + 3);
const moved = p => p.buffer.transfer();
const cloned = p => structuredClone(p.buffer, { transfer: [p.buffer] });

// Each has a loop of its own, so that it is not put where it is called.
function poke(p, how) { for (let k = 0; k < 1; k++) if (how !== null) how(p); return 1; }
function direct(p, at, how) { let s = 0, missing = 0; for (let i = 0; i < 3000; i++) { poke(p, i === at ? how : null); const v = p[i]; if (v === undefined) missing++; else s += v; } return [s, missing, p.length]; }
// The same where the length is asked for again.
function length(p, at, how) { let s = 0, i = 0; for (; i < p.length; i++) { poke(p, i === at ? how : null); s += p[i] ?? 0; } return [s, i, p.length]; }
// A write after it does nothing.
function writes(p, at, how) { let s = 0; for (let i = 0; i < 3000; i++) { poke(p, i === at ? how : null); p[i] = i; s += p[i] ?? 1; } return [s, p.length]; }
// A call of arguments that are spread, which is made otherwise.
function spread(p, at, how) { let s = 0, missing = 0; const args = [p, null]; for (let i = 0; i < 3000; i++) { args[1] = i === at ? how : null; poke(...args); const v = p[i]; if (v === undefined) missing++; else s += v; } return [s, missing, p.length]; }
// A getter, and the valueOf of an operand.
const plain = { x: 0 };
function getter(p, at, how) { let s = 0, missing = 0; const o = how === null ? plain : { get x() { how(p); return 0; } }; for (let i = 0; i < 3000; i++) { const z = (i === at ? o : plain).x; const v = p[i]; if (v === undefined) missing++; else s += v + z; } return [s, missing, p.length]; }
const zero = { valueOf() { return 0; } };
function valueOf(p, at, how) { let s = 0, missing = 0; const o = how === null ? zero : { valueOf() { how(p); return 0; } }; for (let i = 0; i < 3000; i++) { const z = (i === at ? o : zero) * 1; const v = p[i]; if (v === undefined) missing++; else s += v + z; } return [s, missing, p.length]; }
// The property that had the array has another, of the same name.
function other(holder, at, next) { let s = 0; for (let i = 0; i < holder.a.length; i++) { if (i === at) holder.a = next; s += holder.a[i]; } return [s, holder.a.length]; }

const usual = bytes(3000);
// Those that detach have code by the time a loop calls them: a call of one without is left for.
for (let i = 0; i < 20000; i++) for (const how of [moved, cloned]) poke(bytes(8), how);
for (const f of [direct, length, writes, spread, getter, valueOf]) {
  for (let i = 0; i < 2000; i++) { f(bytes(8), 2, moved); f(bytes(8), 2, cloned); }
  for (let i = 0; i < 6000; i++) f(usual, -1, null);
  say(f.name, f(usual, -1, null));
  for (const how of [moved, cloned, moved]) {
    let out;
    try { out = f(bytes(3000), 2000, how); } catch (e) { out = e.constructor.name; }
    say(f.name, out);
    for (let i = 0; i < 300; i++) f(usual, -1, null);
  }
}
for (let i = 0; i < 6000; i++) other({ a: usual }, -1, null);
for (const next of [bytes(100), bytes(5000), new Float64Array([1.5, 2.5])]) say('other', other({ a: bytes(3000) }, 10, next));
