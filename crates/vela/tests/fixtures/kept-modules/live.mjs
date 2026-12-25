export let count = 0; export function inc() { return ++count; }
export function swap() { swap = () => 'second'; return 'first'; }
export default function (x) { return x * 2; }
export class Shape { static #n = 0; constructor(r) { this.r = r; Shape.#n++; } get area() { return this.r ** 2 * Shape.#n; } }
export { inner as hoisted }; function inner() { return arguments.length + /a+/g.source; }
export const fail = () => { const deep = () => { throw new RangeError('deep'); }; deep(); };
export * from './sub-x.mjs'; export * as y from './sub-y.mjs';
