"use strict";
// Equality of every pair of kinds, and replacements that write one- and two-byte text.
const log = []; const vs=[0,-0,NaN,1,"","0","1","object",true,false,null,undefined,[],{},()=>1];
function f(x,y){const a=typeof x,b=typeof y;return [a==b,a!=b,typeof x=="object",typeof x!="function",String(x)==String(y),+(x==null)==+(y==null),!x==!y,!x!=!y].map(Number).join("")}
for(const x of vs)for(const y of vs)log.push(f(x,y));
const s="a/b//c$d/";
for(const w of ["","-","$&","$$","x\u{e9}","\u{2028}"])for(const p of [/\//g,/\/+$/,/^a/,/z/,/\/+/g,/(\w)\//g,/x*/g])log.push(s.replace(p,w),(s+"\u{e9}").replace(p,w),(s+"\u{2028}").replace(p,w));
// The Kelvin sign and the long s: no `k` and `s` without the `u` flag.
const folding = ["k", "s", "K", "S", "a", "_", String.fromCodePoint(0x212a), String.fromCodePoint(0x17f), String.fromCodePoint(0xe9)];
for (const p of [/[^k]/i, /k/i, /[^s]/i, /s/i, /[a-z]/i, /[^a-z]/i, /\w/i, /\W/i, /[^\W1]/i, /[\W1]/i, /[^\w]/i, /[^\D]/i, /./i]) log.push(p.source + " " + folding.map(c => Number(p.test(c))).join(""));
module.exports = log.join("\n");
