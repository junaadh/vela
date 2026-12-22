// Generators bind parameters at the call, before the object is returned.
const log = [];
const t = (label, f) => {
  try {
    log.push(label + " " + f());
  } catch (e) {
    log.push(label + " ! " + e.name + " " + e.message);
  }
};
const show = (v) => (typeof v === "object" && v !== null ? JSON.stringify(v) : String(v));

function* pattern(o) {
  yield o;
}
t("pattern-decl", () => {
  pattern(null);
  return "returned";
});
t("pattern-ok", () => {
  function* g([x]) {
    yield x;
  }
  return g([4]).next().value;
});

const expr = function* ([x]) {
  yield x;
};
t("pattern-expr", () => {
  expr(null);
  return "returned";
});

const obj = {
  *g([x]) {
    yield x;
  },
};
t("pattern-method", () => {
  obj.g(null);
  return "returned";
});

class C {
  *g([x]) {
    yield x;
  }
  static *s([x]) {
    yield x;
  }
  *#p([x]) {
    yield x;
  }
  callPrivate(v) {
    return this.#p(v);
  }
}
t("pattern-class", () => {
  new C().g(null);
  return "returned";
});
t("pattern-static", () => {
  C.s(null);
  return "returned";
});
t("pattern-private", () => {
  new C().callPrivate(null);
  return "returned";
});

async function* apattern([x]) {
  yield x;
}
t("async-pattern", () => {
  apattern(null);
  return "returned";
});
t("async-pattern-ok", () => typeof apattern([1]).next);

async function areject([x]) {
  return x;
}
t("async-plain", () => {
  const p = areject(null);
  p.catch(() => {});
  return typeof p.then;
});

function* simple(a = 1) {
  yield a;
}
t("simple-default", () => simple().next().value);

function* proto(p = (proto.prototype = { tag: "from-default" })) {
  yield this.tag;
}
t("prototype-after-params", () => {
  const it = proto();
  return Object.getPrototypeOf(it).tag;
});

function* dpat([p] = (dpat.prototype = { tag: "pattern-default" })) {
  yield p;
}
t("prototype-pattern-default", () => {
  const it = dpat();
  return Object.getPrototypeOf(it).tag;
});

const outerF = "outer";
function* hoistDefault(x = outerF) {
  function outerF() {
    return "inner";
  }
  yield x;
}
t("hoist-default", () => hoistDefault().next().value);

function* hoistPattern([x] = outerF) {
  function outerF() {
    return "inner";
  }
  yield x;
}
t("hoist-pattern", () => hoistPattern().next().value);

const outerL = "outer-let";
function* tdzDefault(x = outerL) {
  let outerL = "inner-let";
  yield x + outerL;
}
t("tdz-default", () => tdzDefault().next().value);

function* bodyLet() {
  yield seen;
  let seen = 1;
}
t("tdz-body", () => {
  const it = bodyLet();
  return it.next().value;
});

function* firstNext(a = (firstNext.hit = (firstNext.hit | 0) + 1)) {
  yield a;
}
t("next-ignores", () => {
  const it = firstNext();
  const before = firstNext.hit;
  const step = it.next(99);
  return before + " " + step.value + " " + show(step.done);
});

function* unstarted() {
  unstarted.ran = true;
  try {
    yield 1;
  } finally {
    unstarted.fin = true;
  }
}
t("return-unstarted", () => {
  const it = unstarted();
  const step = it.return(7);
  return show(step) + " " + !!unstarted.ran + " " + !!unstarted.fin;
});
t("throw-unstarted", () => {
  const it = unstarted();
  it.throw(new Error("no"));
  return "returned";
});

function* withThis(a = this.n) {
  yield a;
}
t("this-default", () => withThis.call({ n: 5 }).next().value);

function* withArgs(a = arguments.length) {
  yield a;
}
t("arguments-default", () => withArgs().next().value);

function* patternArgs([a] = arguments.length) {
  yield a;
}
t("arguments-pattern", () => patternArgs().next().value);

function* withTarget(a = new.target) {
  yield a;
}
t("new-target-default", () => String(withTarget().next().value));

function* tdzParams(a = b, b) {
  yield a;
}
t("tdz-params", () => {
  tdzParams();
  return "returned";
});

function* tdzPattern([a] = b, [b]) {
  yield a;
}
t("tdz-pattern", () => {
  tdzPattern(undefined, [1]);
  return "returned";
});

function* argsBody(a) {
  yield arguments[0] + a;
}
t("arguments-body", () => argsBody(3).next().value);

function* countOnly() {
  yield arguments.length;
}
t("arguments-length", () => countOnly(1, 2).next().value);

async function* athis(a = this.n) {
  yield a;
}
t("async-this-default", () => typeof athis.call({ n: 1 }).next);

log.join("\n");
