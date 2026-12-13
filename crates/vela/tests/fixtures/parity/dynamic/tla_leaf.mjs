globalThis.trace.push("leaf start");
export const value = await new Promise((resolve) => setTimeout(() => resolve(42), 5));
globalThis.trace.push("leaf done");
