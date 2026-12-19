// Stack traces and arguments in calls between a file and functions compiled at runtime.
const out = [];
const t = (name, f) => {
  let shown;
  try {
    const value = f();
    shown = Object.is(value, -0) ? "-0" : typeof value === "string" || (typeof value === "object" && value !== null) ? JSON.stringify(value) : String(value);
  } catch (error) {
    shown = error.name;
  }
  out.push(name + " => " + shown);
};
const names = (error) => error.stack.split("\n").slice(1).map((line) => line.trim().split(" ")[1]).filter((name) => /^f_/.test(name)).join();
const f_throw = () => { throw new TypeError("x"); };
const f_through = new Function("f", "return function f_through(...a) { return f(...a); }");
const f_count = new Function("return function f_count(a, b, ...rest) { return [arguments.length, a, b, rest.length, rest.at(-1)]; }")();
function f_outer(f) { return f_middle(f); }
function f_middle(f) { return f(); }
const one = f_through(() => f_outer(f_throw)), two = f_through(() => f_outer(one));
for (const [name, f] of [["one", one], ["two", two], ["outer", () => f_outer(two)]]) {
  t(name, () => { try { f(); } catch (error) { return names(error); } });
  t(name + " again", () => { try { f(); } catch (error) { return names(error); } });
}
for (const n of [0, 1, 2, 7, 8, 9, 40]) t("spread " + n, () => f_count(...Array.from({ length: n }, (_, i) => i)));
t("eight", () => f_count(1, 2, 3, 4, 5, 6, 7, 8));
t("nine", () => f_count(1, 2, 3, 4, 5, 6, 7, 8, 9));
t("twelve", () => ({ f_count }).f_count(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12));
const f_down = new Function("up", "return function f_down(n) { return n === 0 ? 0 : 1 + up(n - 1); }")((n) => f_down(n));
t("deep", () => f_down(200));
t("too deep", () => f_down(1e6));
t("after", () => f_down(50));
out.join("\n");
