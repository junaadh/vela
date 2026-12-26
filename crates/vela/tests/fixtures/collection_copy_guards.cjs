// Spreading and copying a Set or a Map takes its items at once: everything that changes how
// one iterates has to be seen, also after many of the same structure were taken that way.
const show = (label, value) => console.log(label, JSON.stringify(value));
const SetProto = Set.prototype, MapProto = Map.prototype;
const take = (set, map) => [[...set], [...map], [...new Set(set)], [...new Map(map)], Array.from(set), [...map.keys()]];
const sets = () => new Set([1, 2, 3]);
const maps = () => new Map([['a', 1], ['b', 2]]);
function warm() { let last; for (let i = 0; i < 50; i++) last = take(sets(), maps()); return last; }
show('plain', warm());
show('empty, after others', take(new Set(), new Map()));
show('empty again', [[...new Set()], [...new Map()]]);
const clearedSet = sets(), clearedMap = maps();
show('before clear', take(clearedSet, clearedMap));
clearedSet.clear(); clearedMap.clear(); clearedSet.add(9);
show('after clear', take(clearedSet, clearedMap));
// The instance's own iterator, also the very function it would inherit, then another.
const own = sets(), ownMap = maps();
own[Symbol.iterator] = SetProto.values; ownMap[Symbol.iterator] = MapProto.entries;
show('own same', take(own, ownMap));
own[Symbol.iterator] = function* () { yield 'own'; }; ownMap[Symbol.iterator] = function* () { yield ['own', 0]; };
show('own other', take(own, ownMap));
show('after own', warm());
for (const [label, proto, name] of [['set', SetProto, Symbol.iterator], ['map', MapProto, Symbol.iterator]]) {
  const was = proto[name];
  proto[name] = function* () { yield [label, 'patched']; };
  show(label + ' prototype patched', take(sets(), maps()));
  proto[name] = was;
  show(label + ' prototype back', take(sets(), maps()));
  Object.defineProperty(proto, name, { get() { console.log(label, 'getter'); return was; }, configurable: true });
  show(label + ' getter', take(sets(), maps()));
  Object.defineProperty(proto, name, { value: was, writable: true, configurable: true });
}
for (const [label, iterator] of [['set', Object.getPrototypeOf(sets().values())], ['map', Object.getPrototypeOf(maps().values())]]) {
  const next = iterator.next;
  iterator.next = function () { const step = next.call(this); if (!step.done) step.value = [label, step.value]; return step; };
  show(label + ' next patched', take(sets(), maps()));
  iterator.next = next;
  show(label + ' next back', take(sets(), maps()));
}
const moved = sets(), movedMap = maps();
Object.setPrototypeOf(moved, { __proto__: SetProto, [Symbol.iterator]: function* () { yield 'moved'; } });
Object.setPrototypeOf(movedMap, { __proto__: MapProto, [Symbol.iterator]: function* () { yield ['moved', 1]; } });
show('other prototype', take(moved, movedMap));
class Mine extends Set { *[Symbol.iterator]() { yield 'mine'; } }
class Plain extends Set {}
show('subclass', [[...new Mine([1])], [...new Plain([1, 2])], [...new Plain([3])]]);
const proxied = new Proxy(sets(), {});
try { show('proxy', [...proxied]); } catch (error) { console.log(error.constructor.name); }
for (const value of [Object.create(SetProto), Object.create(MapProto)]) {
  try { show('no store', [...value]); } catch (error) { console.log(error.constructor.name); }
}
show('end', warm());
