// A trusted source (see primordials.rs): it calls the built-ins through `primordials`.
const {
  ArrayPrototypeJoin,
  ArrayPrototypePush,
  MathMaxApply,
  ObjectGetPrototypeOf,
  ObjectIsFrozen,
  SafeMap,
  StringPrototypeToUpperCase,
} = primordials;

export function collect(): string {
  const out: string[] = [];
  ArrayPrototypePush(out, 'a', 'b');
  const map = new SafeMap([[1, 'x'], [2, 'y']]);
  let keys = 0;
  for (const _ of map.keys()) {
    keys++;
  }
  return ArrayPrototypeJoin([
    ArrayPrototypeJoin(out, ''),
    StringPrototypeToUpperCase('q'),
    MathMaxApply([1, 5, 2]),
    keys,
    ObjectIsFrozen(primordials),
    ObjectGetPrototypeOf(primordials),
  ], '|');
}
