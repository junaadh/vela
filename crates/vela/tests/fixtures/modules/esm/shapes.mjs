import { note } from "./log.mjs";
note("shapes");
export class Circle { constructor(r) { this.r = r; } area() { return 3 * this.r * this.r; } }
const secret = 42;
export { secret as answer, secret };
export default class { kind() { return "default class"; } }
