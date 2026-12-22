// WeakRef and FinalizationRegistry brands, checks, and clone refusal.
const log = [];
const t = (label, f) => {
  try {
    const r = f();
    log.push(label + " " + (r === undefined ? "" : JSON.stringify(r)));
  } catch (e) {
    log.push(label + " ! " + e.name + " " + e.message + " " + (e.code ?? ""));
  }
};

t("weakref", () => { const o = {}; const w = new WeakRef(o); return [w.deref() === o, String(w), Object.keys(w)]; });
t("weakref prim", () => new WeakRef(1));
t("weakref symbol", () => typeof new WeakRef(Symbol("x")).deref());
t("weakref registered", () => new WeakRef(Symbol.for("x")));
t("weakref call", () => WeakRef({}));
t("weakref receiver", () => WeakRef.prototype.deref.call({}));
t("weakref inherit", () => Object.create(new WeakRef({})).deref());
t("fr", () => {
  const r = new FinalizationRegistry(() => {});
  const o = {}, tok = {};
  return [r.register(o, 1) ?? null, r.register(o, 2, tok) ?? null, r.unregister(tok), r.unregister(tok), String(r)];
});
t("fr no callback", () => new FinalizationRegistry());
t("fr call", () => FinalizationRegistry(() => {}));
t("fr bad target", () => new FinalizationRegistry(() => {}).register(1));
t("fr same", () => { const o = {}; new FinalizationRegistry(() => {}).register(o, o); });
t("fr bad token", () => new FinalizationRegistry(() => {}).register({}, 1, 2));
t("fr unregister bad", () => new FinalizationRegistry(() => {}).unregister(1));
t("fr receiver", () => FinalizationRegistry.prototype.register.call({}, {}));
t("clone weakref", () => structuredClone(new WeakRef({})));
t("clone fr", () => structuredClone(new FinalizationRegistry(() => {})));
t("clone inherit", () => structuredClone(Object.create(new WeakRef({}))));

log.join("\n");
