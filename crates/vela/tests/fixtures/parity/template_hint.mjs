const o = { [Symbol.toPrimitive](hint) { return hint; } };
const p = { toString() { return "T"; }, valueOf() { return "V"; } };
let sym = "";
try { `${Symbol("s")}`; } catch (e) { sym = e.constructor.name; }
[`${o}`, o + "", `a${p}b${1}${null}${undefined}${[1,2]}`, p + "", sym].join(" ");
