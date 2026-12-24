const util = require('util');
const out = (name, f) => { try { console.log(name, f()); } catch (e) { console.log(name, e.name, e.code, e.message); } };
for (const S of [ByteLengthQueuingStrategy, CountQueuingStrategy]) {
  out('none', () => new S());
  out('null', () => new S(null));
  out('number', () => new S(1));
  out('array', () => new S([]));
  out('function', () => new S(function f() {}));
  out('empty', () => new S({}));
  out('text', () => new S({ highWaterMark: '7' }).highWaterMark);
  out('nan', () => new S({ highWaterMark: 'x' }).highWaterMark);
  const s = new S({ highWaterMark: 2 });
  out('size', () => [s.size.name, s.size.length, s.size === new S({ highWaterMark: 1 }).size, s.size({ byteLength: 5 })]);
  out('brand', () => Object.getOwnPropertyDescriptor(S.prototype, 'highWaterMark').get.call({}));
  out('sizeBrand', () => Object.getOwnPropertyDescriptor(S.prototype, 'size').get.call({}));
  out('keys', () => [Object.keys(s), Object.keys(S.prototype), Reflect.ownKeys(S.prototype).map(String)]);
  out('tag', () => Object.prototype.toString.call(s));
  out('inspect', () => util.inspect(s));
  out('deep', () => util.inspect({ a: { b: { s } } }, { depth: 1 }));
  out('negative', () => s[util.inspect.custom](-1, {}));
}
