'use strict';
// `for...of` over a `Map` or `Set` read from its store, array patterns lowered once for an
// array and once for an iterator, and `{ __proto__: value }` made with its prototype.
const log = (...parts) => console.log(...parts);
const attempt = (name, run) => {
  try {
    log(name, run());
  } catch (error) {
    log(name, 'threw', error.name + (/not iterable/.test(error.message) ? '' : ': ' + error.message));
  }
};
const map = () => new Map([['a', { v: 1 }], ['b', { v: 2 }], ['c', { v: 3 }]]);

attempt('pairs are new', () => {
  const seen = [];
  for (const pair of map()) seen.push(pair);
  return [seen, seen[0] !== seen[1], Object.isFrozen(seen[0])];
});
attempt('kept parts', () => {
  const read = [];
  for (const [key, { v }] of map()) read.push(() => key + v);
  return read.map((f) => f());
});
attempt('kept rest', () => {
  const kept = [];
  for (const [...all] of map()) kept.push(all);
  for (const [, ...all] of map()) kept.push(all);
  return kept;
});
attempt('more names than parts', () => {
  const kept = [];
  for (const [key, value, third, fourth = 'none'] of map()) kept.push(key, value.v, third, fourth);
  return kept;
});
attempt('assigned', () => {
  const o = {};
  let last;
  for ([o.key, { v: last }] of map());
  for ([o.first] of map()) break;
  return [o, last];
});
attempt('changed while it runs', () => {
  const m = new Map([[1, 'a'], [2, 'b'], [3, 'c']]);
  const seen = [];
  for (const [key, value] of m) {
    seen.push(key + value);
    if (key === 1) m.delete(2);
    if (key === 3) m.set(4, 'd').delete(1);
    if (key === 4) m.set(1, 'again');
  }
  return seen;
});
attempt('cleared while it runs', () => {
  const m = new Map([[1, 'a'], [2, 'b']]);
  const seen = [];
  for (const [key] of m) {
    seen.push(key);
    if (key === 1) {
      m.clear();
      m.set(9, 'z');
    }
  }
  return seen;
});
attempt('many gone while it runs', () => {
  const m = new Map(Array.from({ length: 200 }, (_, i) => [i, i]));
  let sum = 0;
  let passes = 0;
  for (const [key, value] of m) {
    passes++;
    sum += value;
    for (let i = key + 1; i < key + 9; i++) m.delete(i);
  }
  for (const [key] of m) sum += key;
  return [passes, sum, m.size];
});
attempt('loops in loops', () => {
  const m = map();
  const seen = [];
  for (const [outer, { v }] of m) for (const [inner, { v: w }] of m) seen.push(outer + inner + v * w);
  return seen.join();
});
attempt('a default that loops', () => {
  const m = new Map([['x', undefined], ['y', 1]]);
  const names = () => {
    let all = '';
    for (const [key, value = 0] of m) all += key + value;
    return all;
  };
  const seen = [];
  for (const [key, value = names()] of m) seen.push(key, value);
  return seen;
});
attempt('left early', () => {
  const m = map();
  const find = (wanted) => {
    for (const [key, { v }] of m) if (key === wanted) return v;
    return -1;
  };
  outer: for (const [key] of m) {
    for (const [other] of m) if (other === 'b') continue outer; else if (key === 'c') break outer;
  }
  return [find('b'), find('z')];
});
attempt('thrown out of', () => {
  for (const [key, { v }] of new Map([['a', { v: 1 }], ['b', null]])) log('pass', key, v);
});
function* inside(m) {
  for (const [key, value = yield 'default of ' + key] of m) yield [key, value];
}
attempt('generators', () => {
  const m = new Map([['p', undefined], ['q', 2]]);
  const one = inside(m);
  const two = inside(m);
  return [one.next(), two.next(), one.next(1), two.next(7), one.next(), two.next(), one.return('end'), two.next()];
});
class Mine extends Map {}
class Turned extends Map {
  *[Symbol.iterator]() {
    yield ['own', { v: 0 }];
  }
}
attempt('subclasses', () => {
  const seen = [];
  for (const [key, { v }] of new Mine(map())) seen.push(key, v);
  for (const [key, { v }] of new Turned(map())) seen.push(key, v);
  return seen;
});
attempt('sets', () => {
  const set = new Set([[1, 2], [3, 4]]);
  const seen = [];
  for (const [a, b] of set) {
    seen.push(a + b);
    if (seen.length < 4) set.add([a * 10, b * 10]);
  }
  for (const pair of set) seen.push(pair.length);
  return seen;
});
attempt('a map of a proxy', () => {
  for (const [key] of new Proxy(map(), {})) log(key);
});

// What a program puts in the place of the built-in iterators.
const arrayValues = Array.prototype[Symbol.iterator];
attempt("an array iterator of the program's", () => {
  const kept = [];
  Array.prototype[Symbol.iterator] = function () {
    kept.push(this);
    return Reflect.apply(arrayValues, this, []);
  };
  try {
    for (const [key, value] of map()) kept.push(key + value.v);
  } finally {
    Array.prototype[Symbol.iterator] = arrayValues;
  }
  return [kept.length, kept[0] === kept[2], JSON.stringify(kept)];
});
attempt('put there while it runs', () => {
  const kept = [];
  let passes = 0;
  try {
    for (const [key, value] of map()) {
      kept.push(key + value.v);
      if (++passes === 1) {
        Array.prototype[Symbol.iterator] = function () {
          kept.push(this);
          return Reflect.apply(arrayValues, this, []);
        };
      } else {
        Array.prototype[Symbol.iterator] = arrayValues;
      }
    }
  } finally {
    Array.prototype[Symbol.iterator] = arrayValues;
  }
  return JSON.stringify(kept);
});
const MapIterator = Object.getPrototypeOf(new Map().entries());
attempt("a next of the program's", () => {
  const { next } = MapIterator;
  let calls = 0;
  MapIterator.next = function () {
    calls++;
    return Reflect.apply(next, this, []);
  };
  let keys = '';
  try {
    for (const [key] of map()) keys += key;
  } finally {
    MapIterator.next = next;
  }
  return [keys, calls];
});
attempt('a return added in the loop', () => {
  const seen = [];
  const m = map();
  const close = function () {
    seen.push('closed', Object.prototype.toString.call(this), this.next().value);
    return {};
  };
  try {
    for (const [key] of m) {
      seen.push(key);
      MapIterator.return = close;
      break;
    }
    delete MapIterator.return;
    try {
      for (const [key] of m) {
        seen.push(key);
        MapIterator.return = close;
        throw new Error('out');
      }
    } catch (error) {
      seen.push(error.message);
    }
  } finally {
    delete MapIterator.return;
  }
  return seen;
});

// Array patterns.
const steps = (values, notes) => ({
  [Symbol.iterator]() {
    let at = 0;
    return {
      next() {
        notes.push('next');
        return at < values.length ? { value: values[at++], done: false } : { value: undefined, done: true };
      },
      return() {
        notes.push('return');
        return {};
      },
    };
  },
});
for (const make of [(values) => values, (values, notes) => steps(values, notes)]) {
  attempt('declared', () => {
    const notes = [];
    const [{ a }, { a: b }, , c = notes.push('default')] = make([{ a: 1 }, { a: 2 }, 3], notes);
    let [d = 5, [e] = [6]] = make([], notes);
    var [f, { length }] = make(['f', 'four'], notes);
    d += 1;
    return [a, b, c, d, e, f, length, notes.join()];
  });
  attempt('assigned', () => {
    const notes = [];
    const o = { list: [] };
    let x;
    const given = make([1, 2, 3], notes);
    const value = ([o.x, o['y'], x = 9, o.list[0] = 8] = given);
    return [o, x, value === given, notes.join()];
  });
  attempt('in a loop', () => {
    const notes = [];
    const o = { x: 0, y: 0 };
    let sum = 0;
    for (const list of [make([1, 2], notes), [3, 4], make([5, 6], notes)]) {
      [o.x, o.y] = list;
      sum += o.x * 10 + o.y;
    }
    return [sum, notes.join()];
  });
  attempt('a step that fails', () => {
    const notes = [];
    try {
      const [{ a }, { b }] = make([{ a: 1 }, null], notes);
      return [a, b];
    } catch (error) {
      return [error.constructor.name, notes.join()];
    }
  });
  attempt('a name before it is there', () => {
    const [a = b, b] = make([undefined, 1], []);
    return [a, b];
  });
  attempt('a type that changes', () => {
    let k = 0;
    for (const item of [1, 2, 'x', 3]) {
      const [n = 0, { m }] = make([item, { m: item }], []);
      k += n + m;
    }
    return k;
  });
}
attempt('holes and getters', () => {
  const list = [, 2];
  Object.defineProperty(list, 2, { get: () => 'got', enumerable: true });
  const [a = 'hole', b, c = 'none', d = 'past'] = list;
  return [a, b, c, d];
});
attempt('an index of the prototype', () => {
  Array.prototype[1] = 'inherited';
  try {
    const [a, b = 'none'] = [0];
    const kept = [];
    for (const [key, value, third = 'none'] of new Map([[1, 2]])) kept.push(key, value, third);
    return [a, b, kept];
  } finally {
    delete Array.prototype[1];
  }
});
attempt('not iterable', () => {
  const [{ a }] = { length: 1, 0: { a: 1 } };
  return a;
});

// Prototypes of literals.
const proto = { x: 1, get y() { return this.z; }, set w(value) { log('set', value); } };
attempt('first', () => {
  const o = { __proto__: proto, z: 2, w: 3 };
  return [o.x, o.y, Object.keys(o), Object.getPrototypeOf(o) === proto];
});
attempt('later', () => {
  const o = { z: 2, __proto__: proto, w: 3 };
  return [o.x, o.y, Object.keys(o), Object.getPrototypeOf(o) === proto];
});
for (const value of [null, undefined, 5, 'text', true, Symbol.iterator, 1n, [], function f() {}, class {}, new Proxy(proto, {}), Object.prototype]) {
  attempt(typeof value, () => {
    const o = { __proto__: value, a: 1 };
    const found = Object.getPrototypeOf(o);
    return [found === value, found === Object.prototype, Object.keys(o), typeof o.toString, 'length' in o];
  });
}
attempt('what is no prototype', () => {
  const __proto__ = proto;
  const key = '__proto__';
  return [{ __proto__ }, { [key]: proto }, { __proto__() {} }].map((o) => [Object.keys(o), Object.getPrototypeOf(o) === Object.prototype]);
});
attempt('in order', () => {
  const notes = [];
  const note = (name, value) => (notes.push(name), value);
  const o = { __proto__: note('proto', proto), [note('key', 'k')]: note('value', 1), ...note('spread', { s: 1 }) };
  return [notes.join(), Object.keys(o), o.x];
});
attempt('inside each other', () => {
  const o = { __proto__: { __proto__: { deep: 1 }, near: 2 }, own: 3 };
  return [o.deep, o.near, o.own];
});
function* literal() {
  return { __proto__: yield 'proto', a: yield 'a' };
}
attempt('with a yield', () => {
  const made = literal();
  made.next();
  made.next(proto);
  const { value } = made.next(4);
  return [value.a, value.x];
});

// How a pattern inside another fails.
const parts = { a: {}, list: [undefined], deep: [[undefined]] };
const made = () => ({});
let into;
attempt('nested', () => { const { a: { b: { c } } } = parts; });
attempt('nested in what a call gave', () => { const { a: { b } } = made(); });
attempt('nested, assigned', () => { ({ a: { b: into } } = made()); });
attempt('nested in a parameter', () => (({ a: { b } }) => b)({}));
attempt('nested by index', () => { const { [1]: { b } } = made(); });
attempt('an element', () => { const [{ a }] = parts.list; });
attempt('an element, assigned', () => { [{ a: into }] = parts.list; });
attempt('an element of an element', () => { const [[{ a }]] = parts.deep; });
attempt('a property of an element', () => { const [{ a: { b } }] = [{}]; });
attempt('an element of a parameter', () => (([{ a }], x = 1) => a)([null]));
attempt('an entry, assigned', () => { for ([, { v: into }] of new Map([[1, undefined]])); });
attempt('a parameter', () => (({ a }, b) => a)(undefined, 1));
attempt('a later parameter', () => ((x = 1, { a }) => a)(1));
attempt('a property', () => { const { b } = parts.none; });
attempt('an index', () => { const { a } = parts.list[0]; });
