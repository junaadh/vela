// The methods of typed arrays that call back: what they pass, what they make of what comes
// back, and what a callback does to the buffer meanwhile.
const kinds = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array];
const show = (v) => (typeof v === 'bigint' ? v + 'n' : ArrayBuffer.isView(v) ? v.constructor.name + '[' + Array.from(v, String).join() + ']' : String(v));
const tried = (label, f) => {
  try {
    console.log(label, show(f()));
  } catch (error) {
    console.log(label, error.constructor.name, error.message);
  }
};
for (const Kind of kinds) {
  const big = Kind.name.startsWith('Big');
  const a = big ? new Kind([1n, -2n, 300n]) : new Kind([1.5, -2, 300]);
  const two = big ? 2n : 2;
  tried(Kind.name + ' map', () => a.map((x) => x * two));
  tried('filter', () => a.filter((x) => x > (big ? 0n : 0)));
  tried('some', () => a.some((x) => x == 1));
  tried('every', () => a.every((x) => x != 0));
  tried('find', () => a.find((x, i) => i === 2));
  tried('findIndex', () => a.findIndex((x, i) => i === 1));
  tried('findLast', () => a.findLast((x) => x == 1));
  tried('findLastIndex', () => a.findLastIndex((x) => x == 1));
  tried('reduce', () => a.reduce((sum, x) => sum + x));
  tried('reduceRight', () => a.reduceRight((sum, x) => sum + ',' + x, 'from'));
  tried('map to text', () => a.map(String));
  tried('map to a number', () => a.map(() => 7));
  tried('map to nothing', () => a.map(() => {}));
  tried('map to a bigint', () => a.map(() => 7n));
  tried('map to a symbol', () => a.map(() => Symbol()));
  let converted = [];
  tried('map to objects', () => a.map((x, i) => ({ valueOf() { converted.push(i); return big ? BigInt(i) : i; } })));
  console.log(converted.join());
}

const u = new Uint8Array([5, 6, 7]);
const seen = [];
u.forEach(function (value, index, array) {
  seen.push([this.tag, value, index, array === u, arguments.length].join(':'));
}, { tag: 't' });
console.log(seen.join(' '));
u.reduce(function (acc, value, index, array) {
  console.log(this === globalThis || this === undefined, acc, value, index, array === u, arguments.length);
  return acc + value;
});
tried('empty reduce', () => new Uint8Array(0).reduce((x) => x));
tried('empty reduceRight', () => new Uint8Array(0).reduceRight((x) => x, 9));
tried('no function', () => u.map(1));
tried('a class', () => u.map(class {}));
tried('a built-in', () => u.map(Math.sqrt));
tried('a bound one', () => u.map(((k, x) => x * k).bind(null, 3)));
tried('a generator', () => u.find(function* () {}));

// The buffer shrinks, or goes, under the callback: what is gone reads as undefined.
for (const method of ['map', 'forEach', 'filter', 'some', 'every', 'find', 'findIndex', 'findLast', 'findLastIndex', 'reduce', 'reduceRight']) {
  for (const act of ['resize', 'transfer', 'grow']) {
    const buffer = new ArrayBuffer(4, { maxByteLength: 8 });
    const view = new Uint8Array(buffer);
    view.set([1, 2, 3, 4]);
    const got = [];
    tried(method + ' ' + act, () => {
      let first = true;
      const f = (...args) => {
        const reducing = method.startsWith('reduce');
        got.push(String(args[reducing ? 1 : 0]));
        if (first) {
          first = false;
          if (act === 'resize') buffer.resize(2);
          else if (act === 'transfer') buffer.transfer();
          else buffer.resize(8);
        }
        return method === 'every' ? true : method.startsWith('reduce') ? 0 : method === 'filter' ? true : method === 'map' ? 9 : false;
      };
      return method.startsWith('reduce') ? view[method](f, 0) : view[method](f);
    });
    console.log(got.join(), view.length);
  }
}

// Species: asked for before the calls of `map`, after those of `filter`.
class Mine extends Uint8Array {
  static get [Symbol.species]() {
    console.log('species');
    return Uint16Array;
  }
}
tried('subclass map', () => new Mine([1, 2]).map((x) => (console.log('call', x), x * 200)));
tried('subclass filter', () => new Mine([1, 2]).filter((x) => (console.log('call', x), true)));
tried('subclass forEach', () => new Mine([1, 2]).forEach((x) => console.log('call', x)));
const bad = new Uint8Array([1]);
bad.constructor = { [Symbol.species]: function () { return new BigInt64Array(1); } };
tried('other content', () => bad.map((x) => x));
bad.constructor = { [Symbol.species]: function () { return new Uint8Array(0); } };
tried('too small', () => bad.map((x) => x));

// Patched push does not see what filter keeps.
const push = Array.prototype.push;
Array.prototype.push = function () {
  throw new Error('push was called');
};
const kept = new Uint8Array([1, 2, 3]).filter((x) => x > 1);
const bound = new Uint8Array([1, 2, 3]).filter(((x) => x > 1).bind(null));
Array.prototype.push = push;
console.log(show(kept), show(bound));

// What a trace shows.
const lines = (error) => error.stack.split('\n').slice(1, 3).map((line) => line.trim().replace(/\(?[^ (]*typed_callbacks\.cjs/, 'here'));
for (const method of ['map', 'forEach', 'filter', 'some', 'find', 'reduce', 'findLast']) {
  try {
    new Uint8Array([1, 2])[method](function thrower() {
      throw new Error('x');
    }, 0);
  } catch (error) {
    console.log(lines(error).join(' | '));
  }
}
try {
  new Uint8Array([1]).map(() => ({ valueOf() { throw new Error('converting'); } }));
} catch (error) {
  console.log(error.stack.includes('Uint8Array.map'), error.stack.includes('Array.map ('), error.message);
}
