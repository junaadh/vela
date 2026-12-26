'use strict';
// Loops and patterns over a program's own iterators and the built-in ones.
const attempt = (name, run) => {
  try {
    console.log(name, run());
  } catch (error) {
    console.log(name, 'threw', error.name + ': ' + error.message);
  }
};
const loop = (iterable) => {
  const seen = [];
  for (const item of iterable) seen.push(item);
  return seen;
};
const over = (made, notes = []) => ({
  get [Symbol.toStringTag]() { return 'over'; },
  [Symbol.iterator]() {
    notes.push(this === undefined ? 'no this' : 'iterator');
    return made;
  },
});
const list = new Map([['a', 1], ['b', 2], ['c', 3]]);

// The built-in iterators: positions are theirs, whoever moves them.
for (const kind of ['keys', 'values', 'entries']) {
  attempt('map ' + kind, () => loop(list[kind]()));
  attempt('set ' + kind, () => loop(new Set(['x', 'y'])[kind]()));
  attempt('array ' + kind, () => loop(['p', , 'q'][kind]()));
}
attempt('stopped and gone on with', () => {
  const it = list.values();
  const seen = [];
  for (const v of it) {
    seen.push(v);
    break;
  }
  for (const v of it) seen.push('then', v);
  return [seen, loop(it), it.next()];
});
attempt('moved by the body', () => {
  const seen = [];
  const maps = list.entries();
  for (const [key] of maps) seen.push(key, maps.next().value);
  const items = [1, 2, 3, 4, 5].values();
  for (const v of items) seen.push(v, items.next().value);
  return seen;
});
attempt('grown by the body', () => {
  const m = new Map([[1, 1]]);
  const a = [1];
  const seen = [];
  for (const k of m.keys()) {
    seen.push(k);
    if (k < 4) m.set(k + 1, 0).delete(k);
  }
  for (const v of a.values()) {
    seen.push(v);
    if (v < 4) a.push(v + 1);
  }
  return [seen, m.size, a.length];
});
attempt('past its end', () => {
  const a = [1];
  const it = a.values();
  const first = loop(it);
  a.push(2);
  return [first, loop(it)];
});
attempt('pairs are new', () => {
  const kept = [];
  for (const pair of list.entries()) kept.push(pair);
  for (const pair of ['z'].entries()) kept.push(pair);
  return kept;
});
attempt('elements with getters', () => {
  const a = [1, 2];
  Object.defineProperty(a, 1, { get: () => 'got' });
  return loop(a.values());
});
attempt('a typed array', () => loop(new Uint8Array([7, 8]).values()));
attempt('an array-like', () => loop(Array.prototype.values.call({ length: 2, 0: 'zero' })));
attempt('a next of its own', () => {
  const it = list.keys();
  let left = 2;
  it.next = () => (left-- > 0 ? { done: false, value: left } : { done: true });
  return loop(it);
});
attempt('a next taken from another', () => loop(over({ next: list.keys().next })));
attempt('a next of an array for a map', () => {
  const it = list.keys();
  it.next = [].values().next;
  return loop(it);
});
attempt('a return of its own', () => {
  const notes = [];
  const it = list.keys();
  it.return = function () {
    notes.push(this === it, this.next().value);
    return {};
  };
  for (const k of it) {
    notes.push(k);
    break;
  }
  return notes;
});
attempt('nested in one iterator', () => {
  const it = list.keys();
  const seen = [];
  for (const a of it) for (const b of it) seen.push(a + b);
  return seen;
});

// A program's own.
const counter = (to, notes = []) => {
  let at = 0;
  return {
    next(...args) {
      notes.push('next' + args.length);
      return at < to ? { value: at++, done: false } : { value: 'last', done: true };
    },
    return(...args) {
      notes.push('return' + args.length);
      return {};
    },
  };
};
attempt('its calls', () => {
  const notes = [];
  const seen = loop(over(counter(2, notes), notes));
  for (const v of over(counter(2, notes), notes)) break;
  const [a, b = 5] = over(counter(1, notes), notes);
  const [c = [], d = -1, e = `t`] = over(counter(9, notes), notes);
  const all = [...over(counter(2, notes), notes)];
  return [seen, a, b, c, d, e, all, notes.join()];
});
attempt('inherited', () => {
  class Mine {
    at = 0;
    next() { return { value: this.at++, done: this.at > 3 }; }
    [Symbol.iterator]() { return this; }
  }
  class More extends Mine {}
  return [loop(new Mine()), loop(new More()), loop(Object.create(new Mine()))];
});
attempt('a getter', () => {
  let reads = 0;
  const made = { get [Symbol.iterator]() { reads++; return () => counter(1); } };
  const [a] = made;
  return [loop(made), a, reads];
});
attempt('next is read once', () => {
  let reads = 0;
  let left = 2;
  const it = { get next() { reads++; return () => ({ done: left-- === 0 }); } };
  loop(over(it));
  return reads;
});
attempt('a function for an iterator', () => loop(over(Object.assign(() => {}, counter(1)))));
attempt('changed between loops', () => {
  const made = over(counter(1));
  const first = loop(made);
  made[Symbol.iterator] = () => counter(2);
  const second = loop(made);
  delete made[Symbol.iterator];
  return [first, second, loop(made)];
});
for (const [name, value] of [['null', null], ['5', 5], ['text', 'it'], ['undefined', undefined]]) {
  attempt('an iterator that is ' + name, () => loop(over(value)));
  attempt('a pattern of one that is ' + name, () => { const [a] = over(value); return a; });
}
attempt('no next', () => loop(over({})));
attempt('a next that is no function', () => loop(over({ next: 5 })));
attempt('a result that is no object', () => loop(over({ next: () => 5 })));
attempt('no iterator', () => loop({}));
attempt('an iterator method that is no function', () => loop({ [Symbol.iterator]: 5 }));
attempt('one that throws', () => loop({ [Symbol.iterator]() { throw new RangeError('no'); } }));
attempt('a proxy', () => loop(new Proxy([1, 2], {})));
attempt('a set subclass with its own', () => {
  class Odd extends Set {
    [Symbol.iterator]() { return [9, 8].values(); }
  }
  const [a, b = 0, c = 'none'] = new Odd([1]);
  return [loop(new Odd([1])), a, b, c];
});

// Defaults that run nothing, over anything.
attempt('defaults', () => {
  const [a = 1, b = 'two', c = [], d = {}, e = () => 'made', f = null, g = -1] = new Set([undefined, 0]);
  let x, y;
  [x = 3, y = void 0] = 'q';
  const [m = 1, , n = 'n', ...rest] = new Map([[1, 2], [3, 4], [5, 6], [7, 8]]);
  return [a, b, c, d, e(), e.name, f, g, x, y, m, n, rest];
});
attempt('surrogates', () => { const [a, b = 'none', c = 'none'] = 'a\u{1f600}'; return [a, b, c]; });
attempt('indexes of the prototype', () => {
  Array.prototype[1] = 'inherited';
  Array.prototype[2] = 'too';
  try {
    const [a, b] = [0];
    const [c, d, e] = new Set(['c']);
    const [f, g] = over(counter(1));
    const [h, i = 'i'] = 'h';
    return [a, b, c, d, e, f, g, h, i].join();
  } finally {
    delete Array.prototype[1];
    delete Array.prototype[2];
  }
});
attempt('where it throws', () => {
  const failing = { [Symbol.iterator]() { throw new Error('here'); } };
  try {
    for (const v of failing) v;
  } catch (error) {
    return error.stack.split('\n').slice(1, 3).map((line) => line.replace(/ \(?[^ ]*[\\/]/, ' '));
  }
});
