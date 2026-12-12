import lib, { named, fn } from "./lib.cjs";
import * as ns from "./lib.cjs";
import * as obj from "./obj.cjs";
import * as v from "./vals.cjs";
import * as s from "./star.mjs";
import req from "./req.cjs";
import dep from "./dep.cjs";
const out = [named, fn(), lib.later, Object.keys(ns).join(","), ns.default === lib, ns["module.exports"] === lib, Object.keys(obj).join(","), Object.keys(v).join(","), v.a, v.b, v.t, v.c, Object.keys(s).join(","), req, dep].join(" | ");
out;
