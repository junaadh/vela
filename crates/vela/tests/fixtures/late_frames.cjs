// Names in traces and messages of functions compiled when first called, whatever the order
// their code was made in.
const lib = require('./late_frames_lib.cjs');
const show = (steps) => console.log(JSON.stringify([...steps({ list: [1] })]));
for (const at of [59, 3, 31, 0, 58, 1, 30, 2]) show(lib[at]);
const made = new Function('o', "return function* made() { yield new Error('e').stack.split('\\n')[1].trim().split(' (')[0]; o.nothing(); }");
const later = eval("(function evaluated() { return new Error('e').stack.split('\\n')[1].trim().split(' (')[0]; })");
for (const at of [7, 8]) show(lib[at]);
const run = made({});
console.log(later(), run().next().value);
try { const steps = run(); steps.next(); steps.next(); } catch (error) { console.log(error.message); }
