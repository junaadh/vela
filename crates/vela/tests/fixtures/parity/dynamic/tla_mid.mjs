import { value } from "./tla_leaf.mjs";
globalThis.trace.push("mid " + value);
export const doubled = value * 2;
