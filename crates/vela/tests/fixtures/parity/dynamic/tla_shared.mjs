globalThis.trace = [];
const { value } = await import("./tla_leaf_static.mjs");
const mid = await import("./tla_mid.mjs");
[trace.join(","), value, mid.doubled].join(" | ");
