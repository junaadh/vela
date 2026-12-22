// Delays: 0, negative, NaN and over TIMEOUT_MAX are 1 ms; strings convert; later
// delays run later, in the order they are due.
// The long ones are far apart: Node too reads the clock at each call, so a stall between
// two calls longer than the gap changes the order.
const out = [];
setTimeout(() => out.push("200"), 200);
setTimeout(() => out.push("'120'"), "120");
setTimeout(() => out.push("NaN"), NaN);
setTimeout(() => out.push("-5"), -5);
setTimeout(() => out.push("2**31"), 2 ** 31);
setTimeout(() => out.push("10.5"), 10.5);
setTimeout(() => out.push("undefined"));
module.exports = out;
