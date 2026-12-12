import { note } from "./log.mjs";
import { a, late } from "./a.mjs";
note("b");
export function b() { return "b"; }
export function fromB() { return late; }
let early; try { early = late; } catch (e) { early = e.name; }
export { early };
