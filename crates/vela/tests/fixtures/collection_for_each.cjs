// forEach of a Map and a Set: what it passes, and collections that change under it.
const map = new Map([['a', 1], ['b', 2], ['c', 3]]), set = new Set(['x', 'y']);
map.forEach(function (...args) { console.log(args[0], args[1], args[2] === map, args.length, this.name); }, { name: 'this' });
set.forEach(function (...args) { console.log(args[0], args[1], args[2] === set, args.length, this === undefined || this === globalThis); });
console.log(map.forEach(() => 1), new Map().forEach(() => { throw 1; }), new Set().forEach(() => { throw 1; }));

const seen = [];
const changing = new Map([[1, 'a'], [2, 'b'], [3, 'c']]);
changing.forEach((value, key) => {
  seen.push(key + value);
  if (key === 1) { changing.delete(2); changing.set(4, 'd'); }
  if (value === 'c') { changing.delete(3); changing.set(3, 'again'); }
});
console.log(seen.join());
const cleared = new Set([1, 2, 3]), after = [];
cleared.forEach((v) => { after.push(v); if (v === 2) { cleared.clear(); cleared.add(9); } });
console.log(after.join(), cleared.size);
const growing = new Set([0]);
growing.forEach((v) => { if (v < 3000) { growing.add(v + 1); growing.delete(v); } });
console.log(growing.size, [...growing][0]);

const nested = [];
set.forEach((a) => set.forEach((b) => map.forEach((v) => nested.push(a + b + v))));
console.log(nested.join(' '));
for (const c of [map, set]) {
  try { c.forEach((v) => { throw new RangeError('at ' + v); }); } catch (e) { console.log(e.name, e.message); }
  c.delete('a'); c.delete('x');
  for (const bad of [undefined, 5, {}]) {
    try { c.forEach(bad); } catch (e) { console.log(e.name, e.message); }
  }
  try { Object.getPrototypeOf(c).forEach.call([], () => 1); } catch (e) { console.log(e.name, e.message); }
}
console.log([...map.keys()].join(), [...set].join());
set.forEach(console.log.bind(null, 'bound'));
map.forEach(new Proxy((v, k) => console.log('proxy', v, k), {}));

// Functions of every kind, and what they throw.
const boxes = [];
const kinds = {
  'a method': { add(v) { boxes.push(v); } }.add,
  'a built-in': Array.prototype.push,
  'bound': function (v) { boxes.push(this.tag + v); }.bind({ tag: '#' }),
  'async': async (v) => { boxes.push(v); },
  'generator': function* () { boxes.push('never'); },
  'rest': (...rest) => { boxes.push(rest.length); },
  'defaults': (a, b, c, d = 'd') => { boxes.push(d); },
  'arguments': function () { boxes.push(arguments.length); },
  'class': class {},
};
for (const [name, f] of Object.entries(kinds)) {
  for (const c of [new Map([[1, 2], [3, 4]]), new Set([5, 6])]) {
    boxes.length = 0;
    try { c.forEach(f, boxes); } catch (e) { boxes.push(e.name); }
    console.log(name, boxes.map(String).join());
  }
}
function where() {
  for (const c of [new Map([[1, 2]]), new Set([5])]) {
    try { c.forEach(function visit() { throw new Error('here'); }); } catch (e) {
      console.log(e.stack.split('\n').slice(1, 4).map((line) => line.trim().replace(/\(.*[\\/]/, '(')).join(' | '));
    }
  }
}
where();
const deep = new Set([1]);
const down = () => deep.forEach(down);
try { down(); } catch (e) { console.log(e.name); }

// After a throw, and after a loop left early, the store may close its gaps again.
const worn = new Map();
for (let round = 0; round < 50; round++) {
  try { worn.set(round, round).forEach((v, k) => { if (k === round) throw k; }); } catch {}
  for (let i = 0; i < 100; i++) worn.set('t' + i, i);
  for (let i = 0; i < 100; i++) worn.delete('t' + i);
}
let total = 0;
worn.forEach((v, k) => { total += v + k; });
console.log(worn.size, total, [...worn.keys()].slice(0, 5).join());

// Collections of garbage while it runs.
let made = 0;
new Set(Array.from({ length: 3000 }, (_, i) => 'n' + i)).forEach((v, k, s) => { made += [v, { k }, [s.size]].length + v.length; });
console.log(made);
