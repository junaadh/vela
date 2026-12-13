const log = [];
const make = () => ({ [Symbol.iterator]() { let i = 0; return { next() { log.push("next" + i); return { value: i === 1 ? 5 : undefined, done: i++ > 2 }; }, return() { log.push("return"); return {}; } }; } });
const [a = (log.push("defA"), 1), b = (log.push("defB"), 2)] = make();
log.push(a + "," + b);
const [c = 9, , ...d] = make();
log.push(c + "," + d.length);
const [e = 1, f = 2] = [undefined, 3];
log.push(e + "," + f);
let g, h;
[g = 7, h = 8] = make();
log.push(g + "," + h);
function k([x = 1, y = 2] = []) { return x + y; }
log.push(String(k()), String(k([5])));
const [s1 = "a", s2 = "b"] = "x";
log.push(s1 + s2);
log.join(" ");