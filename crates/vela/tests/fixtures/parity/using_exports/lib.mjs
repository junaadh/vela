export const log = [];
using top = { [Symbol.dispose]() { log.push("disposed"); } };
export const k = 2;
export let { a, b: [c] } = { a: 1, b: [3] };
export class K { static v = k + 1; }
export function f() { return k * 10; }
log.push("lib " + k + " " + K.v + " " + f() + " " + a + c);
export default k + 40;
