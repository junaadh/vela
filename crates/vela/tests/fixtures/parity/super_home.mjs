// Home objects for `super`: object methods, classes without `extends`, prototype
// changes, evaluation order, and a null home prototype.
const log = [];
const t = (label, f) => {
  try {
    log.push(label + " " + f());
  } catch (e) {
    log.push(label + " ! " + e.name + " " + e.message);
  }
};
const show = (v) => (typeof v === "object" && v !== null ? JSON.stringify(v) : String(v));

{
  const proto = {
    n: 4,
    m() {
      return "p" + this.tag;
    },
    get g() {
      return "g" + this.tag;
    },
    set s(v) {
      this.seen = v;
    },
  };
  const o = {
    tag: "o",
    method() {
      return super.n + " " + super.m();
    },
    get read() {
      return super.g;
    },
    set write(v) {
      super.s = v;
    },
    keyed(k) {
      return super[k];
    },
  };
  Object.setPrototypeOf(o, proto);
  t("literal", () => o.method());
  t("literal get", () => o.read);
  t("literal set", () => {
    o.write = 9;
    return o.seen;
  });
  t("literal keyed", () => o.keyed("n"));
}

{
  class C {
    constructor() {
      this.tag = "c";
    }
    m() {
      return super.toString === Object.prototype.toString;
    }
    field = super.toString === Object.prototype.toString;
  }
  t("base instance", () => new C().m() + " " + new C().field);
  class S {
    static m() {
      return super.toString === Function.prototype.toString;
    }
    static v = super.toString === Function.prototype.toString;
    static {
      this.b = super.toString === Function.prototype.toString;
    }
  }
  t("base static", () => S.m() + " " + S.v + " " + S.b);
}

{
  class A {
    m() {
      return "A";
    }
    static s() {
      return "AS";
    }
  }
  class B extends A {
    m() {
      return super.m();
    }
    static s() {
      return super.s();
    }
  }
  // Made first: `super()` would follow the class's new prototype.
  const b = new B();
  Object.setPrototypeOf(B.prototype, {
    m() {
      return "P";
    },
  });
  Object.setPrototypeOf(B, {
    s() {
      return "Q";
    },
  });
  t("set proto", () => b.m());
  t("set class", () => B.s());
}

{
  const seen = [];
  const proto = {
    m(a, b) {
      seen.push("m");
      return a + b;
    },
  };
  const o = {
    go() {
      return super.m(
        (seen.push("a"), 1),
        (seen.push("b"), 2),
      );
    },
  };
  Object.setPrototypeOf(o, proto);
  t("call order", () => o.go() + " " + seen.join());
}

{
  const seen = [];
  const first = { k: "first" };
  const second = { k: "second" };
  const home = Object.create(first);
  const key = {
    toString() {
      seen.push("toString");
      Object.setPrototypeOf(home, second);
      return "k";
    },
  };
  const o = {
    read() {
      seen.push("this");
      return super[ (seen.push("key"), key) ];
    },
  };
  Object.setPrototypeOf(o, home);
  t("read order", () => o.read() + " " + seen.join());
}

{
  const seen = [];
  const first = { k: 1 };
  const second = { k: 2 };
  const home = Object.create(first);
  const key = {
    toString() {
      seen.push("toString");
      Object.setPrototypeOf(home, first);
      return "k";
    },
  };
  const o = {
    write() {
      seen.push("this");
      super[ (seen.push("key"), key) ] = (seen.push("rhs"), Object.setPrototypeOf(home, second), 7);
      return this.k + " " + Object.getPrototypeOf(home).k;
    },
  };
  Object.setPrototypeOf(o, home);
  t("write order", () => o.write() + " " + seen.join());
}

{
  const seen = [];
  const first = {
    get k() {
      seen.push("get");
      return 3;
    },
    set k(v) {
      seen.push("set" + v);
    },
  };
  const second = {
    get k() {
      seen.push("get2");
      return 8;
    },
    set k(v) {
      seen.push("set2" + v);
    },
  };
  const home = Object.create(first);
  const o = {
    add() {
      const out = (super.k += (Object.setPrototypeOf(home, second), 1));
      return out;
    },
    inc() {
      return super.k++;
    },
  };
  Object.setPrototypeOf(o, home);
  t("compound", () => {
    const out = o.add();
    return out + " " + seen.join() + " " + o.k;
  });
  Object.setPrototypeOf(home, first);
  seen.length = 0;
  t("update", () => o.inc() + " " + seen.join() + " " + o.k);
}

{
  class A {}
  class B extends A {
    read(k) {
      return super[k];
    }
    write(k, v) {
      super[k] = v;
      return "wrote";
    }
  }
  Object.setPrototypeOf(B.prototype, null);
  const key = {
    toString() {
      log.push("null toString");
      return "k";
    },
  };
  t("null read", () => new B().read("k"));
  t("null read key", () => new B().read(key));
  t("null write", () => new B().write("k", 1));
  t("null write key", () => new B().write(key, 1));
}

{
  class A {
    m() {
      return "A";
    }
  }
  class B extends A {
    m() {
      const f = () => super.m();
      return f();
    }
    nest() {
      class Inner {
        m() {
          return super.toString === Object.prototype.toString;
        }
      }
      return new Inner().m();
    }
  }
  t("arrow", () => new B().m());
  t("nested class", () => new B().nest());
}

{
  class Outer {
    m() {
      class Inner {
        [super.tag]() {
          return "keyed";
        }
      }
      return Object.getOwnPropertyNames(Inner.prototype).sort().join();
    }
  }
  Object.setPrototypeOf(Outer.prototype, { tag: "fromOuter" });
  t("computed outer", () => new Outer().m());
}

{
  const made = [];
  for (let i = 0; i < 2; i++) {
    const o = {
      m() {
        return super.v;
      },
    };
    Object.setPrototypeOf(o, { v: i });
    made.push(o);
  }
  t("loop literal", () => made[0].m() + " " + made[1].m());
  const classes = [];
  for (let i = 0; i < 2; i++) {
    class C {
      m() {
        return super.v;
      }
    }
    Object.setPrototypeOf(C.prototype, { v: i });
    classes.push(new C());
  }
  t("loop class", () => classes[0].m() + " " + classes[1].m());
}

{
  class A {
    constructor() {
      this.x = 1;
    }
  }
  class B extends A {
    constructor() {
      const held = super.x;
      super();
      this.held = held;
    }
  }
  t("before super", () => new B());
}

{
  class A {}
  class B extends A {
    constructor() {
      super();
    }
  }
  t("super call", () => new B() instanceof A);
}

{
  // Keys that branch: what was evaluated before them is still there.
  const k = "";
  class A {
    m() {
      return "A";
    }
    set w(v) {
      this.got = v;
    }
  }
  class B extends A {
    [k || "one"]() {
      return super[k || "m"]();
    }
    two() {
      super[k || "w"] = 2;
      return this.got;
    }
  }
  t("branching keys", () => new B().one() + " " + new B().two());
}

log.join("\n");
