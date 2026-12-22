// `super()` uses the active constructor's [[Prototype]], read after the arguments.
// Literal direct eval may use `super` where that call site allows it.
const log = [];
const t = (label, f) => {
  try {
    log.push(label + " " + f());
  } catch (e) {
    log.push(label + " ! " + e.name + " " + e.message);
  }
};
// Only the class of an early error: its wording is the compiler's.
const early = (label, f) => {
  try {
    log.push(label + " " + f());
  } catch (e) {
    log.push(label + " ! " + e.name);
  }
};
const show = (v) => (typeof v === "object" && v !== null ? JSON.stringify(v) : String(v));

class P {
  constructor(x) {
    this.p = x;
  }
}
class R {
  constructor(x) {
    this.r = x;
  }
}

{
  class Q extends P {
    constructor() {
      super((Object.setPrototypeOf(Q, R), 1));
    }
  }
  t("arg proto", () => show(new Q()));
}

{
  class Q extends P {
    constructor(x) {
      super(x);
    }
  }
  Object.setPrototypeOf(Q, R);
  t("after set", () => show(new Q(2)));
  Reflect.setPrototypeOf(Q, P);
  t("reflect back", () => show(new Q(3)));
  Q.__proto__ = R;
  t("proto set", () => show(new Q(4)));
}

{
  class Q extends P {
    constructor() {
      super((Object.setPrototypeOf(Q, {}), 1));
    }
  }
  t("arg object", () => new Q());
}

{
  let ran = 0;
  class Q extends P {
    constructor() {
      super((ran++, Object.setPrototypeOf(Q, {}), 1));
    }
  }
  t("args first", () => new Q());
  t("args ran", () => ran);
}

{
  class Q extends null {}
  t("extends null", () => new Q());
  class S extends null {}
  Object.setPrototypeOf(S, R);
  t("null then R", () => show(new S(5)));
}

{
  class Q extends P {
    constructor(x) {
      super(x);
    }
  }
  class T extends R {}
  t("reflect construct", () => show(Reflect.construct(Q, [6], T)));
}

{
  class Q extends P {}
  Object.setPrototypeOf(Q, R);
  t("default", () => show(new Q(7)));
  class F extends P {
    f = 1;
  }
  Object.setPrototypeOf(F, R);
  t("default fields", () => show(new F(8)));
}

{
  class Q extends P {}
  class S extends Q {}
  Object.setPrototypeOf(Q, R);
  t("subclass", () => show(new S(9)));
}

{
  const made = [];
  for (const Base of [P, R]) {
    class Q extends Base {}
    made.push(Q);
  }
  Object.setPrototypeOf(made[0], R);
  t("loop", () => show(new made[0](10)) + " " + show(new made[1](11)));
}

{
  const handler = {};
  const Parent = new Proxy(R, handler);
  class Q extends Parent {}
  t("proxy parent", () => show(new Q(12)));
}

{
  class A {
    m() {
      return "A";
    }
    n(x) {
      return "A" + x;
    }
  }
  class B extends A {
    m() {
      return eval("super.m()");
    }
    n(x) {
      return eval("super.n(x)");
    }
    get g() {
      return eval("super.m()");
    }
    arrow() {
      return (() => eval("super.m()"))();
    }
    nested() {
      return function () {
        return eval("super.m()");
      };
    }
  }
  const b = new B();
  t("eval super.m", () => b.m());
  t("eval super.n", () => b.n(1));
  t("eval getter", () => b.g);
  t("eval arrow", () => b.arrow());
  early("eval nested fn", () => b.nested()());
}

{
  class A {
    constructor(x) {
      this.x = x;
    }
  }
  class B extends A {
    constructor() {
      eval("super(13)");
      this.via = eval("super.x");
    }
  }
  t("eval super()", () => show(new B()));
}

{
  const o = {
    m() {
      return eval("super.m()");
    },
  };
  Object.setPrototypeOf(o, {
    m() {
      return "home";
    },
  });
  t("eval object", () => o.m());
}

{
  class A {
    m() {
      return "A";
    }
    static m() {
      return "S";
    }
  }
  class B extends A {
    f = eval("super.m()");
    static s = eval("super.m()");
    static {
      this.block = eval("super.m()");
    }
  }
  t("eval field", () => new B().f);
  t("eval static field", () => B.s);
  t("eval static block", () => B.block);
}

{
  class B extends P {
    constructor() {
      super(1);
    }
    m() {
      return eval("super(1)");
    }
  }
  early("eval super() in method", () => new B().m());
}

{
  t("indirect", () => (0, eval)("1+1"));
}

log.join("\n");
