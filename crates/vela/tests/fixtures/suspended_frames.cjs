// Run with --expose-gc. A frame that waits holds what it was given, and nothing of the calls
// that used its place before.
const turn = () => new Promise((resolve) => setImmediate(resolve));
const refs = [];
// Leaves `value` in the registers of many frames.
const smear = (value, depth) => {
  const all = [value, value, value, value, value, value, value, value];
  return depth === 0 ? all.length : smear(value, depth - 1) + Math.max(all.length, depth, [value, all].length);
};
const drop = () => { const value = { n: refs.length }; refs.push(new WeakRef(value)); smear(value, 20); };
async function waits(a, b) {
  await turn();
  gc();
  const sum = [a, b, a + b, String(a), { a, b }, [a, [b]]].length + Math.max(a, b, a * b);
  await turn();
  return sum;
}
function* gives(a, b) {
  yield a;
  gc();
  yield [a, b, a + b, String(a), { a, b }].length;
}
(async () => {
  for (let i = 0; i < 5; i++) {
    drop();
    await waits(1, 2);
    drop();
    const it = gives(1, 2);
    it.next();
    await turn();
    it.next();
  }
  await turn();
  gc();
  await turn();
  console.log('held', refs.filter((ref) => ref.deref() !== undefined).length);
})();
