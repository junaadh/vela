import { order, note } from "./log.mjs";
import makeAnon, { count, inc, arrow } from "./counter.mjs";
import * as ns from "./counter.mjs";
import Anonymous, { Circle, answer } from "./shapes.mjs";
import fortyTwo from "./expr.mjs";
import * as all from "./all.mjs";
import { a, aFromB } from "./a.mjs";
import { early } from "./b.mjs";
note("main");
const out = [];
out.push(count, inc(), count, ns.count, inc(), ns.count, all.count);
out.push(makeAnon(), makeAnon.name, arrow(), new Anonymous().kind(), Anonymous.name, new Circle(2).area(), answer, fortyTwo);
out.push(Object.keys(ns).join(), Object.keys(all).join(), typeof all.Circle, all.increment === inc, all.counterNs === ns);
out.push(a(), aFromB(), early, order.join());
try { count = 5; out.push("no"); } catch (e) { out.push(e.name); }
try { ns.count = 5; out.push("no"); } catch (e) { out.push(e.name); }
out.push(Object.getPrototypeOf(ns), Object.isExtensible(ns), "inc" in ns, ns.nothing);
"" + out.join(" | ");
