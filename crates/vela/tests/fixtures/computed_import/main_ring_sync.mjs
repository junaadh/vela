import './main_ring_sync_b.mjs';
import './ring_c.mjs';
export const a = 1;
const name = './ring_a.mjs';
import(name).then((ns) => console.log('main', Object.keys(ns).join()));
