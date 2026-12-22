// Map and Set records across collections: dead ones are freed and array ids reused.
const log = [];
const garbage = (n) => {
  let last = 0;
  for (let i = 0; i < n; i++) {
    const map = new Map([["k" + i, i]]);
    const set = new Set([i, -0, NaN]);
    const list = [i, i + 1, i + 2];
    last += map.get("k" + i) + set.size + list.length;
  }
  return last;
};
const kept = [];
for (let round = 0; round < 40; round++) {
  const map = new Map();
  const set = new Set();
  for (let i = 0; i < 40; i++) {
    map.set("key" + i, round + i);
    map.set(i, i);
    set.add(i);
  }
  for (let i = 0; i < 36; i++) {
    map.delete("key" + i);
    map.delete(i);
    set.delete(i);
  }
  map.set(-0, "zero");
  map.set(NaN, "nan");
  map.set("late" + round, round);
  set.add(100 + round);
  kept.push([map, set, map.keys()]);
  garbage(2000);
}
let sum = 0;
for (const [map, set, keys] of kept) {
  sum += map.size + set.size + map.get("key39") + set.has(39);
  sum += [...keys].length;
}
log.push("sum " + sum);
const [map, set] = kept[7];
log.push([...map].join(";"));
log.push([...set].join(","));
log.push([map.get(0), map.get(+0), map.get(NaN), map.has("late7"), set.has(107)].join(","));
const walked = new Set([1, 2, 3]);
const seen = [];
for (const v of walked) {
  seen.push(v);
  garbage(500);
  if (v === 1) {
    walked.clear();
    walked.add(4);
  }
}
log.push(seen.join(",") + " " + walked.size);
for (let i = 0; i < 100000; i++) {
  const array = [i];
  if (array[0] !== i || array.length !== 1) log.push("bad array " + i);
}
log.push("done " + garbage(20000));
log.join("\n");
