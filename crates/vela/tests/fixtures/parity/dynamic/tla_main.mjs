globalThis.trace = [];
const [mid, leaf] = await Promise.all([import("./tla_mid.mjs"), import("./tla_leaf.mjs")]);
let failed = "";
try { await import("./tla_fail.mjs"); } catch (e) { failed = e.name + ": " + e.message; }
let again = "";
try { await import("./tla_fail.mjs"); } catch (e) { again = e.message; }
[trace.join(","), mid.doubled, leaf.value, failed, again, Object.keys(mid).join()].join(" | ");
