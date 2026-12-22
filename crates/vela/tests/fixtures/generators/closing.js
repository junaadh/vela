var r = [];
r.push(({ m() {} }).m.name, ({ *g() {} }).g.name, ({ return() {} }).return.name);
function* closing() { try { yield 1; yield 2; } finally { r.push("closed"); } }
for (const x of closing()) { if (x === 1) break; }
r.push("--");
const [first] = closing();
r.push(first);
function f() { const [a] = closing(); return a; }
r.push(f());
module.exports = r.join(",");
