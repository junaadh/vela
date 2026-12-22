const lines = [];
const t = (name, f) => {
  try {
    lines.push(name + " " + f());
  } catch (error) {
    lines.push(name + " caught " + error);
  }
};
const key = { toString() { throw 1; } };
const proxy = new Proxy({}, {
  has() { throw 2; },
  get() { throw 3; },
  set() { throw 4; },
  ownKeys() { throw 5; },
});
t("get", () => ({})[key]);
t("set", () => { ({})[key] = 1; });
t("in", () => key in {});
t("literal", () => ({ [key]: 1 }));
t("choice", () => JSON.stringify({ [["k"]]: lines.length > 2 ? "many" : "few", 7: lines.length > 90 ? 1 : 2 }));
t("has", () => "x" in proxy);
t("proxy get", () => proxy.x);
t("proxy call", () => proxy.x());
t("proxy set", () => { proxy.x = 1; });
t("proxy index", () => proxy[["x"]]);
t("spread", () => ({ ...proxy }));
t("spread getter", () => ({ ...{ get a() { throw 6; } } }));
t("rest", () => { const { a, ...rest } = { a: 1, get b() { throw 7; } }; return rest; });
t("inherited", () => Object.create(proxy).x);
module.exports = lines.join("\n");
