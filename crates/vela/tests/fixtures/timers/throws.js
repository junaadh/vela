// An exception from a timer callback is uncaught: the run ends.
setTimeout(() => {
  throw new RangeError("from a timer");
}, 1);
setTimeout(() => {}, 100);
module.exports = [];
