// Node 26 gives: 1 true default true true name,list,__proto__,extra true
import data from "./data.json" with { type: "json" };
import again from "./data.json" with { type: "json" };
import * as ns from "./data.json" with { type: "json" };
import viaRequire from "./req.cjs";
data.extra = 1;
[again.extra, data === again, Object.keys(ns).join(), ns.default === data, viaRequire === data, Object.keys(viaRequire).join(), Object.getPrototypeOf(data) === Object.prototype].join(" ");
