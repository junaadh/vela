function g() { return new Error("x").stack; }
const frames = (stack, n) => stack.split("\n").slice(1, 1 + n).map((line) => line.split(__filename).join("FILE")).join(" ; ");
module.exports = frames(g(), 2) + " | " + frames(new Error("top").stack, 1);
