globalThis.slowRuns = (globalThis.slowRuns ?? 0) + 1;
await new Promise((resolve) => setTimeout(resolve, 5));
export const slow = {};
