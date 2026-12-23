// The entry is in a cycle.
import './main_ring_b.mjs';
import './ring_c.mjs';
export const a = 1;
const name = './ring_a.mjs';
console.log('main', Object.keys(await import(name)).join());
