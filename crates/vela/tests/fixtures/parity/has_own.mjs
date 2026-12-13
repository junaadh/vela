// Object.hasOwn and hasOwnProperty: ToObject and ToPropertyKey, in the spec's order.
const out = [];
const key = { toString() { out.push("key"); return "1"; } };
for (const [object, name] of [[{ a: 1 }, "a"], [Object.create({ a: 1 }), "a"], ["abc", "length"], ["abc", 1], [[5], 0], [{ 1: 2 }, key]]) {
  out.push(Object.hasOwn(object, name));
}
out.push(({ 1: 2 }).hasOwnProperty(key), (5).hasOwnProperty("x"), [1].hasOwnProperty("length"));
try { Object.prototype.hasOwnProperty.call(null, key); } catch (e) { out.push(e.message); }
try { Object.hasOwn(undefined, key); } catch (e) { out.push(e.constructor.name); }
out.push(Object.hasOwn.length, Object.hasOwn.name);
out.join(" | ");
