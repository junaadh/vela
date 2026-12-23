// WebAssembly.Tag, JSTag and Exception: thrown and caught on both sides.
const out = [];
const text = (v) => typeof v === 'bigint' ? v + 'n' : typeof v === 'function' ? 'function ' + v.name + '/' + v.length : Array.isArray(v) ? '[' + v.map(text).join() + ']' : typeof v === 'string' ? v : v !== null && typeof v === 'object' ? Object.prototype.toString.call(v) : String(v);
const show = (n, f) => { try { out.push(n + ' ' + text(f())); } catch (e) { out.push([n, 'throws', e?.name, e?.constructor?.name, e?.message ?? text(e)].join(' ')); } };
const u = (n) => { const r = []; do { let b = n & 127; n >>>= 7; if (n) b |= 128; r.push(b); } while (n); return r; };
const str = (s) => [...u(s.length), ...Buffer.from(s)];
const sec = (id, items) => { const b = [...u(items.length), ...items.flat()]; return [id, ...u(b.length), ...b]; };
const mod = (...s) => new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0, ...s.flat()]);
const body = (...c) => { const b = [0, ...c, 11]; return [...u(b.length), ...b]; };
const make = (bytes, imports) => new WebAssembly.Instance(new WebAssembly.Module(bytes), imports).exports;
const I = 0x7f, L = 0x7e, X = 0x6f;
const { Tag, Exception, JSTag } = WebAssembly;

// Constructors.
const t = new Tag({ parameters: ['i32', 'i64'] });
show('tag', () => [t, Object.keys(t).length, Tag.length]);
for (const [n, v] of [['none', undefined], ['empty', {}], ['number', { parameters: 1 }], ['string', { parameters: 'i32' }], ['bad', { parameters: ['i32', 'x'] }], ['no parameters', { parameters: [] }], ['array like', { parameters: { length: 1, 0: 'f64' } }]]) show('tag ' + n, () => new Tag(v));
show('tag call', () => Tag({ parameters: [] }));
const e = new Exception(t, [1, 2n]);
show('exception', () => [e, e instanceof Error, e.stack, Exception.length, String(e), 'message' in e]);
show('exception is', () => [e.is(t), e.is(new Tag({ parameters: ['i32', 'i64'] })), e.is(JSTag)]);
show('exception is other', () => e.is({}));
show('exception args', () => [e.getArg(t, 0), e.getArg(t, 1)]);
show('exception arg far', () => e.getArg(t, 2));
show('exception arg negative', () => e.getArg(t, -1));
show('exception arg none', () => e.getArg(t));
show('exception arg tag', () => e.getArg(new Tag({ parameters: ['i32', 'i64'] }), 0));
show('exception arg no tag', () => e.getArg(1, 0));
show('exception converts', () => new Exception(new Tag({ parameters: ['i32', 'f32', 'externref'] }), ['7.5', true, e]).getArg);
show('exception bad value', () => new Exception(t, [1, 2]));
show('exception few', () => new Exception(t, [1]));
show('exception not iterable', () => new Exception(t, {}));
show('exception no values', () => new Exception(t));
show('exception no tag', () => new Exception({}, []));
show('exception of JSTag', () => new Exception(JSTag, [1]));
show('exception call', () => Exception(t, [1, 2n]));
show('exception stack', () => [typeof new Exception(t, [1, 2n], { traceStack: true }).stack, new Exception(t, [1, 2n], { traceStack: false }).stack, new Exception(t, [1, 2n], {}).stack]);
show('exception options', () => new Exception(t, [1, 2n], 1).stack);
show('is on other', () => Exception.prototype.is.call({}, t));
for (const k of ['Tag', 'Exception']) for (const p of Reflect.ownKeys(WebAssembly[k].prototype)) show(k + ' ' + String(p), () => { const d = Object.getOwnPropertyDescriptor(WebAssembly[k].prototype, p); return [d.value ?? d.get, d.set ?? '', d.writable ?? '', d.enumerable, d.configurable]; });

// (import "m" "t" (tag i32 i64)) (func (export "throw") (param i32 i64) throw 0) (export "t" (tag 0))
const throws = mod(sec(1, [[0x60, 2, I, L, 0]]), sec(2, [[...str('m'), ...str('t'), 4, 0, 0]]), sec(3, [[0]]), sec(7, [[...str('throw'), 0, 0], [...str('t'), 4, 0]]), sec(10, [body(0x20, 0, 0x20, 1, 0x08, 0)]));
show('module kinds', () => JSON.stringify([WebAssembly.Module.imports(new WebAssembly.Module(throws)), WebAssembly.Module.exports(new WebAssembly.Module(throws))]));
show('tag exported', () => make(throws, { m: { t } }).t === t);
show('thrown by wasm', () => { try { make(throws, { m: { t } }).throw(3, 4n); } catch (x) { return [x, x instanceof Exception, x.is(t), x.getArg(t, 0), x.getArg(t, 1), x.stack]; } });
show('tag import type', () => make(throws, { m: { t: new Tag({ parameters: ['i32'] }) } }));
show('tag import other', () => make(throws, { m: { t: {} } }));

// (func (export "f") (result i32) block (result i32 i64) try_table (catch t 0) call $f i32.const -1 return end unreachable end drop)
const kinds = [[0x60, 0, 2, I, L], [0x60, 0, 0], [0x60, 0, 1, I], [0x60, 2, I, L, 0]];
const catches = mod(sec(1, kinds), sec(2, [[...str('m'), ...str('f'), 0, 1], [...str('m'), ...str('t'), 4, 0, 3]]), sec(3, [[2]]), sec(7, [[...str('f'), 0, 1]]),
  sec(10, [body(0x02, 0, 0x1f, 0x40, 1, 0, 0, 0, 0x10, 0, 0x41, 0x7f, 0x0f, 0x0b, 0x00, 0x0b, 0x1a)]));
show('caught by wasm', () => make(catches, { m: { t, f() { throw new Exception(t, [42, 1n]); } } }).f());
show('nothing thrown', () => make(catches, { m: { t, f() {} } }).f());
show('other tag passes', () => { const other = new Tag({ parameters: ['i32', 'i64'] }), x = new Exception(other, [1, 1n]); try { make(catches, { m: { t, f() { throw x; } } }).f(); } catch (y) { return y === x; } });
show('error passes', () => { const x = new RangeError('mine'); try { make(catches, { m: { t, f() { throw x; } } }).f(); } catch (y) { return y === x; } });
show('primitive passes', () => { try { make(catches, { m: { t, f() { throw 'text'; } } }).f(); } catch (y) { return y; } });
show('wasm to wasm', () => { const thrower = make(throws, { m: { t } }).throw; return make(catches, { m: { t, f: () => thrower(9, 1n) } }).f(); });

// (func (export "f") (result externref) block (result externref) try_table (catch t 0) call $f end ref.null extern end)
const jsTag = mod(sec(1, [[0x60, 1, X, 0], [0x60, 0, 0], [0x60, 0, 1, X]]), sec(2, [[...str('m'), ...str('f'), 0, 1], [...str('m'), ...str('t'), 4, 0, 0]]), sec(3, [[2], [0]]), sec(7, [[...str('f'), 0, 1], [...str('throw'), 0, 2]]),
  sec(10, [body(0x02, X, 0x1f, 0x40, 1, 0, 0, 0, 0x10, 0, 0x0b, 0xd0, X, 0x0b), body(0x20, 0, 0x08, 0)]));
show('JSTag catches', () => { const x = new Error('a'); return [make(jsTag, { m: { t: JSTag, f() { throw x; } } }).f() === x, make(jsTag, { m: { t: JSTag, f() { throw undefined; } } }).f(), make(jsTag, { m: { t: JSTag, f() { throw null; } } }).f()]; });
show('JSTag throws', () => { const x = {}; try { make(jsTag, { m: { t: JSTag, f() {} } }).throw(x); } catch (y) { return y === x; } });
show('JSTag leaves exceptions', () => { const x = new Exception(t, [1, 2n]); try { return make(jsTag, { m: { t: JSTag, f() { throw x; } } }).f(); } catch (y) { return y === x; } });
show('JSTag leaves traps', () => { const trap = make(mod(sec(1, [[0x60, 0, 0]]), sec(3, [[0]]), sec(7, [[...str('f'), 0, 0]]), sec(10, [body(0)]))).f; return [make(jsTag, { m: { t: JSTag, f() { try { trap(); } catch (x) { throw x; } } } }).f(), 0]; });

// (func (export "f") block (result exnref) try_table (catch_all_ref 0) call $f return end unreachable end throw_ref)
const rethrow = mod(sec(1, [[0x60, 0, 0]]), sec(2, [[...str('m'), ...str('f'), 0, 0]]), sec(3, [[0]]), sec(7, [[...str('f'), 0, 1]]),
  sec(10, [body(0x02, 0x69, 0x1f, 0x40, 1, 3, 0, 0x10, 0, 0x0f, 0x0b, 0x00, 0x0b, 0x0a)]));
show('rethrown', () => [new Exception(t, [1, 2n]), new Error('x'), 'text', undefined].map((x) => { try { make(rethrow, { m: { f() { throw x; } } }).f(); } catch (y) { return y === x; } }));
show('trap is not caught', () => { const trap = make(mod(sec(1, [[0x60, 0, 0]]), sec(3, [[0]]), sec(7, [[...str('f'), 0, 0]]), sec(10, [body(0)]))).f; make(rethrow, { m: { f: trap } }).f(); });

show('member JSTag', () => { const d = Object.getOwnPropertyDescriptor(WebAssembly, 'JSTag'); return [d.value instanceof Tag, d.writable, d.enumerable, d.configurable]; });
module.exports = out.join('\n');
