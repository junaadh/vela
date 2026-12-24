// Strict code inside a sloppy file: what a function's `arguments` and `this` are.
"not a directive for the file", 0;
const show = (what, ...values) => console.log(what, JSON.stringify(values));
const probe = (what, f) => {
  try { show(what, f()); } catch (error) { console.log(what, error.name); }
};
const sloppyThis = function () { return this === globalThis; };

(function () {
  "use strict";
  function merge() { for (var e = arguments.length, r = Array(e), a = 0; a < e; a++) r[a] = arguments[a]; return r; }
  function first(a) { arguments[0] = 9; return [a, this === undefined]; }
  function deeper(a) { return (function (b) { arguments[0] = a; b = 7; return [b, arguments[0], this === undefined]; })(1); }
  probe("merge", () => merge(1, 2, 3));
  probe("strict function", () => first(1));
  probe("deeper", () => deeper(5));
  probe("callee", () => (function () { return arguments.callee; })());
  probe("undeclared", () => { (function () { notDeclared1 = arguments.length; })(1); });
  probe("block function", () => { { function hidden() {} } return typeof hidden; });
  probe("defaults", () => (function (a, b = a) { arguments[0] = 4; return [a, b]; })(1));
  probe("generator", () => [...(function* (a) { arguments[0] = 3; yield a; })(1)]);
})();

const strictArrow = () => {
  "use strict";
  function inner(a) { arguments[0] = 9; return [a, this === undefined]; }
  return [inner(1), (function () { return typeof this; })()];
};
probe("strict arrow", strictArrow);

function classes() {
  const seen = [];
  const see = function (value) { seen.push(value); return "k" + seen.length; };
  class Parent {}
  class A extends (function (a) { arguments[0] = 9; see([a, this === undefined]); return Parent; })(1) {
    static x = (function (a) { arguments[0] = 9; return [a, this === undefined]; })(1);
    [(function (a) { arguments[0] = 9; return see([a, this === undefined]); })(1)]() {}
    static { see((function (a) { arguments[0] = 9; return [a, typeof this]; })(1)); }
    method(a) { arguments[0] = 9; return [a, (function (b) { arguments[0] = 9; return [b, this === undefined]; })(1)]; }
    get g() { return (() => (function (b) { arguments[0] = 9; return b; })(1))(); }
  }
  return [seen, A.x, new A().method(1), new A().g, Object.getOwnPropertyNames(A.prototype)];
}
probe("classes", classes);
probe("undeclared in a key", () => { class B { [undeclared2 = "x"]() {} } return "made"; });
probe("undeclared in a parent", () => { class B extends (undeclared3 = Object) {} return "made"; });
probe("delete in a key", () => { class B { [delete Object.freeze({ a: 1 }).a]() {} } return "made"; });
probe("sloppy after a class", () => { class B {} undeclared4 = 1; return [undeclared4, sloppyThis()]; });

function mapped(a, b) {
  arguments[0] = 9;
  b = 8;
  return [a, arguments[1], this === globalThis, typeof arguments.callee];
}
probe("sloppy function", () => mapped(1, 2));
probe("sloppy in a sloppy", () => (function () { return (function (a) { a = 5; return [arguments[0], this === globalThis]; })(1); })());
probe("strict in a sloppy", () => (function () { return (function (a) { "use strict"; a = 5; return [arguments[0], this === undefined]; })(1); })());
probe("sloppy arrow", () => (() => { { function seen() {} } return typeof seen; })());
