// Delays: 0, negative, NaN and over TIMEOUT_MAX are 1 ms; strings convert; later
// delays run later, in the order they are due.
const out = [];
setTimeout(() => out.push("50"), 50);
setTimeout(() => out.push("'20'"), "20");
setTimeout(() => out.push("NaN"), NaN);
setTimeout(() => out.push("-5"), -5);
setTimeout(() => out.push("2**31"), 2 ** 31);
setTimeout(() => out.push("10.5"), 10.5);
setTimeout(() => out.push("undefined"));
out;
