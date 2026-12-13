globalThis.answer = 42;
let r = [typeof globalThis, globalThis.Array === Array, typeof globalThis.parseInt, global === globalThis, answer, typeof answer, typeof nope];
answer = 43;
r.push(globalThis.answer);
try { nope; } catch (e) { r.push(e.name + ": " + e.message); }
try { nope2 = 1; } catch (e) { r.push(e.name); }
r.push(Object.keys(globalThis).join("+"), Object.getOwnPropertyDescriptor(globalThis, "Array").enumerable, String(globalThis.undefined), typeof toString);
r.join(" | ");
