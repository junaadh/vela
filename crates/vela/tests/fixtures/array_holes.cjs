// Holes: which elements the methods see, also when callbacks change the array, and when a
// prototype has elements.
const text = (a) => Object.keys(a).join() + '|' + a.length;
const make = () => { const a = [1, , 3]; a[2000] = 'z'; a[2005] = undefined; return a; };
const seen = (name, change) => {
  const a = make(), at = [];
  const visit = (...given) => {
    const i = typeof given[1] === 'number' ? given[1] : given[2];
    at.push(i);
    if (at.length === 1) change(a);
    return name === 'every' || name === 'filter' || name === 'map' || (name.startsWith('reduce') && i);
  };
  const result = name.startsWith('reduce') ? a[name](visit, 0) : a[name](visit);
  const few = at.length > 20 ? at.length + ' of them, the last ' + at.at(-1) : at.join();
  console.log(name, few, Array.isArray(result) ? text(result) : String(result));
};
const names = ['forEach', 'map', 'filter', 'some', 'every', 'reduce', 'reduceRight', 'flatMap', 'find', 'findIndex', 'findLast', 'findLastIndex'];
const changes = {
  nothing() {}, adds(a) { a[7] = 7; a[1999] = 8; a[3000] = 9; }, deletes(a) { delete a[2000]; }, shortens(a) { a.length = 5; },
  describes(a) { Object.defineProperty(a, 9, { get: () => 'got', configurable: true, enumerable: true }); },
  inherits() { Array.prototype[1500] = 'up'; }, extends(a) { Object.setPrototypeOf(a, Object.assign(Object.create(Array.prototype), { 1600: 'mine' })); },
};
for (const [how, change] of Object.entries(changes)) {
  console.log('--', how);
  for (const name of names) {
    seen(name, change);
    delete Array.prototype[1500];
  }
}
Array.prototype[1] = 'P';
console.log(1 in [1, , 3], 3 in [1, , 3], JSON.stringify([1, , 3]), [1, , 3].indexOf('P'), String([1, , 3].reverse()));
delete Array.prototype[1];
const a = make();
console.log(1 in a, 2 in a, '1' in a, '2' in a, 2000 in a, 2006 in a, -1 in a, 1.5 in a, 'length' in a, 4294967295 in a);
console.log(JSON.stringify([1, , 3, [, ,], { a: [, 1] }]), JSON.stringify([, 1], null, 2), JSON.stringify([, 1], (key, value) => value ?? 'none'));
console.log(text(make().reverse()), text(make().sort()), text(make().slice(1, 2001)), make().indexOf(undefined), make().includes(undefined));
class Kind extends Array {}
Kind.prototype[1] = 'kind';
const kind = Kind.from([1, 2, 3]);
delete kind[1];
console.log(kind[1], 1 in kind, JSON.stringify(kind), kind.map((x) => x).join());
