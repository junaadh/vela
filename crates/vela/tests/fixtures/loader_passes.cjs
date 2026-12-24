// What the loader moves, skips and joins must not show: constants made before a loop,
// stores nothing reads, a condition asked twice, returned constants, array passes.
const show = (name, run) => {
  let result;
  try { result = run(); } catch (error) { result = error.name + ': ' + error.message; }
  console.log(name, result);
};
const list = [1, 2, 3];
show('returned null', () => { const f = (a, b) => (a || b ? 'yes' : null); return [f(1), f(0, 1), f(), f(0, 0)]; });
show('returned plain', () => { const f = (n) => { if (n === 0) return; if (n === 1) return true; if (n === 2) return false; return n > 3 ? undefined : null; }; return [0, 1, 2, 3, 4].map(f); });
show('returned through finally', () => { const f = () => { try { return null; } finally { list.at(0); } }; return f(); });
show('asked twice', () => { const f = (a, b) => { let out = ''; if (a && b) out += 'both'; if (a) out += 'a'; if (a && !b) out += 'only'; return out; }; return [f(1, 1), f(1, 0), f(0, 1)]; });
show('holes', () => { const out = []; for (const x of [1, , 3]) out.push(x); return out; });
show('hole on the prototype', () => { Array.prototype[1] = 'p'; try { const out = []; for (const x of [1, , 3]) out.push(x); return out; } finally { delete Array.prototype[1]; } });
show('getter in a hole', () => {
  let asked = 0;
  Object.defineProperty(Array.prototype, 1, { configurable: true, get() { asked++; if (asked > 1) throw new RangeError('twice'); return 'got'; } });
  try { let out = ''; for (const x of [1, , 3]) out += x; let caught; try { for (const x of [1, , 3]) out += x; } catch (error) { caught = error.message; } return out + caught; } finally { delete Array.prototype[1]; }
});
show('grows', () => { const a = [1, 2]; const out = []; for (const x of a) { out.push(x); if (a.length < 5) a.push(x * 10); } return out; });
show('shrinks', () => { const a = [1, 2, 3, 4]; const out = []; for (const x of a) { out.push(x); a.pop(); } return out; });
show('becomes another', () => { let a = [1, 2]; const out = []; for (const x of a) { out.push(x); a = null; } return out; });
show('outer variable', () => { let x = 'before'; for (x of []); const first = x; for (x of list) if (x === 2) break; return [first, x]; });
show('outer after a throw', () => { let x = 0; try { for (x of list) if (x === 2) throw new Error('stop'); } catch {} return x; });
show('captured each pass', () => { const out = []; for (const x of list) out.push(() => x); return out.map((f) => f()); });
show('captured and changed', () => { const out = []; for (let x of list) { out.push(() => x); x *= 2; } return out.map((f) => f()); });
show('nested', () => { const out = []; for (const a of list) for (const b of [a, a * 2]) { if (b === 4) continue; out.push(b); } return out; });
show('labels', () => { const out = []; outer: for (const a of list) { for (const b of list) { if (b === 2) continue outer; if (a === 3) break outer; out.push(a + b); } } return out; });
show('map, set and string', () => { const out = []; for (const [k, v] of new Map([[1, 2], [3, 4]])) out.push(k + v); for (const x of new Set(list)) out.push(x); for (const c of 'a\u{1f600}b') out.push(c); return out; });
show('iterator closes', () => { const log = []; const it = { [Symbol.iterator]: () => ({ next: () => ({ value: 1, done: false }), return() { log.push('closed'); return {}; } }) }; const f = () => { for (const x of it) return x; }; log.push(f()); try { for (const x of it) throw new Error('out'); } catch (error) { log.push(error.message); } return log; });
show('array then iterator', () => { const f = (it) => { const out = []; for (const x of it) { if (x > 2) break; out.push(x); } return out; }; return [f(list), f(new Set(list)), f(list.values()), f((function* () { yield 1; yield 5; })()), f([])]; });
show('no iterator', () => { for (const x of 5) return x; });
show('too early', () => { const f = () => { const g = y; let y = 1; return g; }; return f(); });
show('too early in a loop', () => { const out = []; for (let i = 0; i < 2; i++) { try { out.push(z); } catch (error) { out.push(error.message); } let z = i; out.push(z); } return out; });
show('too early by one way', () => { const f = (a) => { switch (a) { case 1: let v = 'one'; return v; case 2: return v; } }; let late; try { f(2); } catch (error) { late = error.message; } return [f(1), late]; });
show('set twice', () => { const f = (a) => { let v; if (a) v = 1; else v = 2; v = v + 1; let w = undefined; w = v; return w; }; return [f(0), f(1)]; });
show('kept for a handler', () => { const f = (g) => { let step = 'none'; try { step = 'first'; g(1); step = 'second'; g(2); step = 'third'; } catch { return step; } return step; }; return [f(() => {}), f((n) => { if (n === 2) throw 0; }), f(() => { throw 0; })]; });
show('kept for a finally', () => { const out = []; const f = (n) => { let v = 'a'; try { v = 'b'; if (n) return v; v = 'c'; } finally { out.push(v); } v = 'd'; return v; }; return [f(0), f(1), out.join()]; });
show('constant used after', () => { const out = []; for (let i = 0; i < 3; i++) { const text = i === 1 ? 'a constant' : 'another one'; out.push(text + ' ' + -1); } return out; });
show('constant in a loop never entered', () => { let out = 'x'; for (let i = 0; i < 0; i++) out += 'a constant'; do { out += 'once more'; } while (out.length < 3); return out; });
show('jump into a loop', () => { const out = []; let i = 0; if (list.length) i = 1; while (i < 3) { out.push('step ' + i++); } return out; });
show('assigned in the condition', () => { let m; const out = []; const re = /[a-c]/g; while ((m = re.exec('xaybzc')) !== null) out.push(m[0]); return [out, m]; });
show('generator', () => { function* g(a) { for (const x of a) { const y = yield x; if (y) { yield 'got ' + y; } } } const it = g(list); return [it.next().value, it.next('hi').value, it.next().value, [...it]]; });
show('names in messages', () => { const f = (first) => { const inner = () => first; let unset, other = {}; inner(); other.x = 1; return unset(); }; return f(1); });
show('names of constructors', () => { const f = () => { const held = 1; const keep = () => held; const Made = keep(); return new Made(); }; return f(); });
show('arguments', () => { function f(a, b) { a = b; let c = a; c = c + 1; return [arguments[0], a, c]; } return f(1, 2); });
show('super once', () => { class A {} class B extends A { constructor(n) { if (n) super(); if (n > 1) super(); } } const out = [new B(1) instanceof A]; for (const n of [0, 2]) try { new B(n); } catch (error) { out.push(error.message); } return out; });
(async () => {
  const out = [];
  for (const x of [1, Promise.resolve(2)]) out.push(await x);
  for await (const x of [Promise.resolve(3), 4]) { if (x === 4) break; out.push(x); }
  const none = await (async (a) => (a ? 'some' : null))(0);
  console.log('async', out, none);
})();
