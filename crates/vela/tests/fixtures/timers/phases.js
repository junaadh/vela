// The loop's phases against Node: immediates queued in a timer run before a zero
// timeout queued with them; ticks and microtasks run after every callback; timers due
// together run in order; an immediate queued by an immediate waits for the next turn.
const out = [];
setTimeout(() => {
  out.push("timer 1");
  setTimeout(() => out.push("timeout from timer"), 0);
  setImmediate(() => {
    out.push("immediate from timer");
    process.nextTick(() => out.push("tick from immediate"));
  });
  Promise.resolve().then(() => out.push("micro from timer 1"));
  process.nextTick(() => out.push("tick from timer 1"));
}, 40);
setTimeout(() => out.push("timer 2"), 40);
setTimeout(function (a, b) {
  out.push("args " + a + b + " this " + (this instanceof Object && typeof this.ref === "function"));
}, 60, "x", "y");
let n = 0;
const interval = setInterval(() => {
  out.push("interval " + ++n);
  if (n === 3) {
    clearInterval(interval);
  }
}, 70);
setImmediate(function (v) {
  out.push("immediate " + v + " this " + (typeof this.hasRef === "function"));
  setImmediate(() => out.push("immediate from immediate"));
}, 1);
setImmediate(() => out.push("immediate 2"));
module.exports = out;
