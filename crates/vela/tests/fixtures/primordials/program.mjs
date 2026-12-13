// The program patches what the probe uses; the probe goes on working.
import { collect } from "probe:primordials";
const before = collect();
const fail = () => { throw new Error("patched"); };
Array.prototype.push = fail;
Array.prototype.join = fail;
String.prototype.toUpperCase = fail;
Math.max = fail;
Map.prototype.keys = fail;
Object.isFrozen = fail;
before + " ; " + collect() + " ; " + typeof primordials;
