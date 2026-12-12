let a, b, t, c;
const p = { a: 1 };
module.exports = Object.create(p);
Object.defineProperty(module.exports, "t", { get() { throw new Error("boom"); }, enumerable: true });
module.exports.b = 2;
0 && (module.exports = { a, b, t, c });
