// From the main module, a zero timeout runs before an immediate: Node leaves this
// order to chance, Vela picks timers first.
const out = [];
setImmediate(() => out.push("immediate"));
setTimeout(() => out.push("timeout"), 0);
module.exports = out;
