const log = [];
Promise.resolve().then(() => log.push("p1"));
process.nextTick(() => { log.push("t1"); Promise.resolve().then(() => log.push("p-from-t")); process.nextTick(() => log.push("t-from-t")); });
queueMicrotask(() => { log.push("m1"); process.nextTick(() => log.push("t-from-m")); });
Promise.resolve().then(() => { log.push("p2"); });
log.push("sync");
module.exports = log;