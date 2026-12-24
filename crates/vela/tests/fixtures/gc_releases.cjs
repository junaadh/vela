// What variables let go of, `gc()` frees: one set to null, and one of a call that ended.
const refs = [];
function setToNull() {
  let held = { big: new Array(10) };
  refs.push(new WeakRef(held));
  held = null;
  setImmediate(() => { globalThis.gc(); });
}
function earlier(n) {
  const kept = { n };
  const other = [kept];
  refs.push(new WeakRef(other[0]));
}
function later(n) {
  let a, b, c;
  if (n < 0) { a = {}; b = [a]; c = b[0]; return c; }
  globalThis.gc();
  setImmediate(() => { console.log(refs.map((ref) => ref.deref())); });
}
setToNull();
setImmediate(() => { earlier(1); earlier(2); setImmediate(() => later(1)); });
