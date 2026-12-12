import { note } from "./log.mjs";
note("counter");
export let count = 0;
export function inc() { count++; return count; }
export default function () { return "anon"; }
export const arrow = () => 1;
