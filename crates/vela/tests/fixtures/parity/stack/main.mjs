import cjs from "./frames.cjs";
const url = import.meta.url;
const frames = (stack, n) => stack.split("\n").slice(1, 1 + n).map((line) => line.split(url).join("URL")).join(" ; ");
function f() { return new Error("x").stack; }
const arrow = () => f();
[frames(f(), 2), frames(arrow(), 3), frames(new Error("top").stack, 1), cjs].join(" | ");
