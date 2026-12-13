// A project for Node 18 and TypeScript 4.5: `satisfies` (4.9) and `toSorted` (Node 20).
type Pt = { x: number };
const p = { x: 2 } satisfies Pt;
const sorted = typeof [].toSorted === "function" ? [3, 1, 2].toSorted() : [3, 1, 2].slice().sort();
sorted.join() + ":" + p.x;
