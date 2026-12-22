// Assigning a `super` property: forms, evaluation order, the receiver, and failures.
// The expected value is Node's output of this file.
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
  class A {
    constructor() {
      this.base = 1;
    }
  }
  A.prototype.n = 2;
  class B extends A {
    setNamed(v) {
      return (super.base = v);
    }
    setKeyed(k, v) {
      return (super[k] = v);
    }
    add(v) {
      return (super.n += v);
    }
    inc() {
      return super.n++;
    }
    pre(k) {
      return ++super[k];
    }
    nullish(v) {
      return (super.n ??= v);
    }
    orEq(v) {
      return (super.n ||= v);
    }
    andEq(v) {
      return (super.n &&= v);
    }
    obj(o) {
      ({ a: super.x } = o);
      return this.x;
    }
    arr(o) {
      [super.y] = o;
      return this.y;
    }
    each(xs) {
      const seen = [];
      for (super.z of xs) seen.push(this.z);
      return seen.join();
    }
    keys(o) {
      const seen = [];
      for (super.w in o) seen.push(this.w);
      return seen.join();
    }
  }
  t("named", () => {
    const b = new B();
    return show(b.setNamed(4)) + " " + b.base + " " + Object.hasOwn(b, "base");
  });
  t("keyed", () => {
    const b = new B();
    return show(b.setKeyed("k", 5)) + " " + b.k;
  });
  t("add", () => {
    const b = new B();
    return show(b.add(3)) + " " + b.n + " " + A.prototype.n;
  });
  t("inc", () => {
    const b = new B();
    return show(b.inc()) + " " + b.n + " " + A.prototype.n;
  });
  t("pre", () => {
    const b = new B();
    return show(b.pre("n")) + " " + b.n + " " + A.prototype.n;
  });
  t("nullish miss", () => {
    const b = new B();
    return show(b.nullish(9)) + " " + Object.hasOwn(b, "n");
  });
  t("nullish hit", () => {
    const b = new B();
    A.prototype.n = undefined;
    const r = b.nullish(9);
    A.prototype.n = 2;
    return show(r) + " " + b.n;
  });
  t("or miss", () => {
    const b = new B();
    return show(b.orEq(9)) + " " + Object.hasOwn(b, "n");
  });
  t("or hit", () => {
    const b = new B();
    A.prototype.n = 0;
    const r = b.orEq(9);
    A.prototype.n = 2;
    return show(r) + " " + b.n;
  });
  t("and miss", () => {
    const b = new B();
    A.prototype.n = 0;
    const r = b.andEq(9);
    A.prototype.n = 2;
    return show(r) + " " + Object.hasOwn(b, "n");
  });
  t("and hit", () => {
    const b = new B();
    return show(b.andEq(9)) + " " + b.n;
  });
  t("obj", () => show(new B().obj({ a: 7 })));
  t("arr", () => show(new B().arr([8])));
  t("each", () => new B().each([1, 2, 3]));
  t("in", () => new B().keys({ p: 1, q: 1 }));
}

{
  const steps = [];
  const key = {
    toString() {
      steps.push("toString");
      return "p";
    },
  };
  class A {}
  class B extends A {
    plain(v) {
      steps.push("plain");
      return (super[key] = v);
    }
    compound(v) {
      steps.push("compound");
      return (super[key] += v);
    }
    update() {
      steps.push("update");
      return ++super[key];
    }
    skip(v) {
      steps.push("skip");
      return (super[key] ??= v);
    }
    take(v) {
      steps.push("take");
      return (super[key] ??= v);
    }
    pat(o) {
      steps.push("pat");
      ({ a: super[key] } = o);
      return this.p;
    }
  }
  t("order plain", () => {
    steps.length = 0;
    const b = new B();
    const rhs = {
      valueOf() {
        steps.push("rhs");
        return 1;
      },
    };
    Object.defineProperty(A.prototype, "p", {
      configurable: true,
      set(v) {
        steps.push("set");
        this.got = v;
      },
      get() {
        steps.push("get");
        return 0;
      },
    });
    b.plain(rhs);
    return steps.join();
  });
  t("order compound", () => {
    steps.length = 0;
    const b = new B();
    b.compound(3);
    return steps.join() + " " + b.got;
  });
  t("order update", () => {
    steps.length = 0;
    const b = new B();
    b.update();
    return steps.join() + " " + b.got;
  });
  t("order skip", () => {
    steps.length = 0;
    const b = new B();
    A.prototype.p = 4;
    b.skip({
      valueOf() {
        steps.push("rhs");
        return 8;
      },
    });
    return steps.join();
  });
  t("order take", () => {
    steps.length = 0;
    const b = new B();
    A.prototype.p = undefined;
    b.take({
      valueOf() {
        steps.push("rhs");
        return 8;
      },
    });
    return steps.join() + " " + b.got;
  });
  t("order pat", () => {
    steps.length = 0;
    const b = new B();
    const o = {
      get a() {
        steps.push("get a");
        return 6;
      },
    };
    b.pat(o);
    return steps.join();
  });
}

{
  class A {
    set v(x) {
      this.seen = x;
      this.who = this;
    }
    get v() {
      return this.seen;
    }
  }
  class B extends A {
    put(x) {
      super.v = x;
      return this.seen + " " + (this.who === this);
    }
  }
  t("setter this", () => new B().put(11));
}

{
  class A {}
  Object.defineProperty(A.prototype, "ro", { value: 1, writable: false });
  class B extends A {
    write() {
      super.ro = 2;
    }
  }
  t("readonly", () => new B().write());
}

{
  class A {}
  class B extends A {
    write() {
      Object.defineProperty(this, "own", { value: 1, writable: false });
      super.own = 2;
    }
  }
  t("readonly own", () => new B().write());
}

{
  class A {}
  Object.defineProperty(A.prototype, "go", { get() { return 1; } });
  class B extends A {
    write() {
      super.go = 2;
    }
  }
  t("getter only", () => new B().write());
}

{
  class A {}
  class B extends A {
    write() {
      Object.freeze(this);
      super.x = 1;
    }
  }
  t("frozen", () => new B().write());
}

{
  class A {}
  Object.setPrototypeOf(
    A.prototype,
    new Proxy(Object.prototype, {
      set() {
        return false;
      },
    }),
  );
  class B extends A {
    write() {
      super.px = 1;
    }
  }
  t("proxy", () => new B().write());
}

{
  class A {}
  class B extends A {
    static put(v) {
      return (super.s = v);
    }
  }
  t("static", () => show(B.put(12)) + " " + B.s + " " + Object.hasOwn(B, "s") + " " + A.s);
}

{
  class A {}
  class B extends A {
    static put(v) {
      super.s = v;
    }
    static get s() {
      return 0;
    }
  }
  t("redefine", () => B.put(1));
}

{
  class A {}
  class B extends A {
    put(v) {
      const f = () => (super.a = v);
      return f();
    }
    keyed(k, v) {
      const f = () => (super[k] = v);
      return f();
    }
  }
  t("arrow", () => {
    const b = new B();
    return show(b.put(13)) + " " + b.a;
  });
  t("arrow keyed", () => {
    const b = new B();
    return show(b.keyed("b", 14)) + " " + b.b;
  });
}

{
  class A {}
  class B extends A {
    constructor() {
      const k = {
        toString() {
          throw new Error("key");
        },
      };
      super[k] = 1;
    }
  }
  t("before super", () => new B());
}

{
  class A {}
  class B extends A {
    each(xs, k) {
      const seen = [];
      for (super[k] of xs) seen.push(this.p);
      return seen.join();
    }
  }
  t("each keyed", () => new B().each([4, 5], "p"));
}

log.join("\n");
