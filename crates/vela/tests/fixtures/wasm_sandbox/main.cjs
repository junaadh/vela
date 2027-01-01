// WebAssembly's sandbox, and what a call takes and gives. The same in an executable that has the
// module's code ahead of time. The expected output is Node's.
const fs = require('node:fs');
const path = require('node:path');
const bytes = fs.readFileSync(path.join(__dirname, 'box.wasm'));
const out = [];
const show = (v) => typeof v === 'bigint' ? v + 'n' : Object.is(v, -0) ? '-0' : Array.isArray(v) ? '[' + v.map(show) + ']' : String(v);
const say = (name, f) => {
  try { out.push(name + ' ' + show(f())); } catch (e) { out.push([name, 'throws', e?.name, e?.message].join(' ')); }
};
let imported = (x) => x * 2;
let number = (x) => x + 0.5;
const module_ = new WebAssembly.Module(bytes);
say('exports', () => WebAssembly.Module.exports(module_).map((e) => e.name).join());
say('imports', () => WebAssembly.Module.imports(module_).map((e) => e.module + '.' + e.name).join());
say('missing import', () => new WebAssembly.Instance(module_, { m: {} }));
const x = new WebAssembly.Instance(module_, { m: { f: (v) => imported(v), g: (v) => number(v) } }).exports;

say('store', () => x.store(8, 42));
say('load', () => x.load(8));
say('load last', () => x.load(65532));
say('load past', () => x.load(65533));
say('load negative', () => x.load(-1));
say('store past', () => x.store(65536, 1));
say('load guard', () => x.loadFar(0));
say('load guard end', () => x.loadFar(-1));
say('after traps', () => x.load(8));

const before = x.memory.buffer;
say('grow in wasm', () => x.grow(1));
say('detached', () => [before.byteLength, x.memory.buffer.byteLength, before === x.memory.buffer].join());
say('load grown', () => x.load(65536));
const second = x.memory.buffer;
say('grow from js', () => x.memory.grow(1));
say('detached too', () => [second.byteLength, x.memory.buffer.byteLength].join());
say('grow too far', () => x.grow(5));
say('size', () => x.size());

say('indirect', () => x.indirect(0) === x.load(5));
say('indirect wrong type', () => x.indirect(1));
say('indirect null', () => x.indirect(2));
say('indirect past', () => x.indirect(3));
say('indirect negative', () => x.indirect(-1));

say('forever', () => x.forever(0));
say('after forever', () => x.load(8));
say('divide', () => x.div(7, 0));
say('overflow', () => x.div(-2147483648, -1));
say('remainder', () => x.rem(7, 0));
say('unreachable', () => x.unreachable());
say('stack of a trap', () => { try { x.div(1, 0); } catch (e) { return e instanceof WebAssembly.RuntimeError; } });

say('i32 of values', () => [x.callF('21'), x.callF(null), x.callF(undefined), x.callF(true), x.callF(2 ** 32 + 5), x.callF(-1.9), x.callF()]);
say('valueOf', () => x.callF({ valueOf() { out.push('valueOf'); return 4; } }));
say('symbol', () => x.callF(Symbol()));
say('bigint as i32', () => x.callF(1n));
say('i64', () => [x.add64(1n, 2n), x.add64(2n ** 63n - 1n, 1n), x.add64('3', true)]);
say('number as i64', () => x.add64(1, 2));
say('f32', () => [x.f32(0.1), x.f32(-0), x.f32(NaN), x.f32(1e300), x.f32()]);
say('f64', () => [x.f64(0.1), x.f64(-0), x.f64(NaN), x.f64('2.5'), x.f64(null), x.f64(4, 5)]);
say('two results', () => x.pair(1, 2));
say('two results of values', () => x.pair('1', {}));
say('length and name', () => [x.load.length, x.load.name, x.pair.length, x.size.name]);

imported = (v) => ({ valueOf() { out.push('result valueOf'); return v + 1; } });
say('import result', () => x.callF(1));
imported = (v) => String(v);
say('import string', () => x.callF(7));
imported = () => 1n;
say('import bigint', () => x.callF(7));
number = () => undefined;
say('import nothing', () => x.callG(7));
number = () => -0;
say('import -0', () => x.callG(7));
const thrown = new Error('mine');
imported = () => { throw thrown; };
say('import throws', () => { try { x.callF(1); } catch (e) { return e === thrown; } });
imported = (v) => x.load(-v);
say('trap through import', () => x.callF(1));
imported = (v) => x.grow(0) + x.callG(v);
number = (v) => v;
say('nested', () => x.callF(3));
imported = (v) => x.callF(v + 1);
say('recursion through imports', () => x.callF(0));
imported = (v) => v;
say('after recursion', () => x.callF(5));

// Modules that are no file of the program, and bytes that are no module.
say('from bytes', () => WebAssembly.Module.exports(new WebAssembly.Module(new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]))).length);
say('valid', () => [WebAssembly.validate(bytes), WebAssembly.validate(bytes.subarray(0, 40))]);
say('cut short', () => new WebAssembly.Module(bytes.subarray(0, 40)));
console.log(out.join('\n'));
