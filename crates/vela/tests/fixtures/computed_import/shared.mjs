globalThis.sharedRuns = (globalThis.sharedRuns ?? 0) + 1;
export const runs = () => globalThis.sharedRuns;
export let count = 0;
export function bump() { count++; }
export class Kept {}
