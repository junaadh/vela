// An immediate lets go of its callback once that has run, before the microtasks, and when it is cleared.
const out = [];
const state = (when, immediate) => out.push(when + " " + typeof immediate._onImmediate);
const first = setImmediate(() => {
  state("inside", first);
  Promise.resolve().then(() => state("in a microtask", first));
});
setImmediate(() => state("in the next one", first));
const cleared = setImmediate(() => out.push("never"));
clearImmediate(cleared);
state("cleared", cleared);
module.exports = out;
