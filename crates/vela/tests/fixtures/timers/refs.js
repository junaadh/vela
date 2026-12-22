// unref() lets the run end without a timer (or an immediate); ref() and hasRef();
// refresh() and close().
const out = [];
const late = setTimeout(() => out.push("never: unref"), 200);
out.push("hasRef " + late.hasRef() + " " + (late.unref() === late) + " " + late.hasRef());
setImmediate(() => out.push("unref immediate, run while timers keep the loop")).unref();
const back = setTimeout(() => out.push("ref again"), 30).unref();
back.ref();
const again = setTimeout(() => {
  out.push("refreshed " + count);
  if (++count < 2) {
    again.refresh();
  }
}, 45);
let count = 0;
const closed = setTimeout(() => out.push("never: closed"), 5);
out.push("close " + (closed.close() === closed));
module.exports = out;
