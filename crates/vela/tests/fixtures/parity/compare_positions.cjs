// An operand's method is called from the comparison, also when that is a statement's test.
const bad = { valueOf() { throw new Error('x'); } }; const at = (f) => { try { f(); } catch (e) { return e.stack.split('\n')[2].match(/:(\d+:\d+)\)?$/)[1]; } };
module.exports = [at(() => {
  if (bad < 2) return 1;
}), at(() => {
  if (bad > 2) return 1;
}), at(() => {
  while (1 < bad) return 1;
}), at(() => {
  for (let i = 0; i < bad; i++) return 1;
}), at(() => {
  return bad < 2 ? 1 : 2;
}), at(() => {
  if (bad <= 2) return 1;
}), at(() => {
  if (bad == 2) return 1;
}), at(() => {
  if (1 && bad < 2) return 1;
}), at(() => {
  do { } while (bad < 2);
})].join(' ');
