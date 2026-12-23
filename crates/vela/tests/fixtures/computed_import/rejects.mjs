globalThis.rejected = (globalThis.rejected ?? 0) + 1;
await null;
throw new Error('rejected ' + globalThis.rejected);
