import { note } from "./log.mjs";
import { b, fromB } from "./b.mjs";
note("a");
export function a() { return "a" + b(); }
export const late = "late";
export function aFromB() { return fromB(); }
