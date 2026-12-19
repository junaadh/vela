"use strict";
// JSON texts: repeated, odd and escaped keys, what is not JSON, revivers, long runs, and UTF-8 of the same.
const log=[];
const tryP=(s,r)=>{try{const v=JSON.parse(s,r);
log.push(JSON.stringify(v),Object.prototype.toString.call(v),v&&typeof v=="object"?Object.keys(v).join()+"|"+Object.getOwnPropertyNames(v).join()+"|"+(Object.getPrototypeOf(v)===Object.prototype):"")}catch(e){log.push(e.name+(e instanceof SyntaxError))}};
const bs=String.fromCharCode(92),U=bs+"u";
for(const s of ['{}','[]','[[],{}]','{"a":1,"b":2,"a":3}','{"a":1,"a":{"a":2,"a":[1,2]}}','{"__proto__":{"x":1},"a":2}','{"a":2,"__proto__":null,"__proto__":5}','{"2":1,"1":2,"b":3,"0":4}','{"a":{"b":{"c":[1,{"d":[2,3,{"e":4}]},5]},"z":1},"y":2}','{"a":1,}','[1,]','[1,{"a":[2,{"b":]}]','{"a" 1}','{"":1,"":2}','{"toString":1,"constructor":2}','"a'+bs+'nb'+bs+'t'+bs+'"'+bs+bs+bs+'/"','"'+U+'0041'+U+'d83d'+U+'de00'+U+'d800x"','{"'+U+'0061":1,"a":2,"b'+bs+'n":3}','"'+bs+'x"','"\t"','"12345678'+bs+'n123456789'+bs+'n1234567"','"\u{e9}'+bs+'n\u{0e08}'+bs+'t12345678901234567890"'])for(const wide of ["","\u{0e08}"])for(const r of [undefined,(k,v)=>v,function(k,v,c){log.push(k+":"+(c&&c.source));return v}])tryP(wide?'{"w":"'+wide+'","v":'+s+'}':s,r);
const many={};
for(let i=0;i<3000;i++)many["k"+i*7%3001]=i;
const ms=JSON.stringify(many);
const mp=JSON.parse(ms);
log.push(Object.keys(mp).length,JSON.stringify(mp)===ms,JSON.stringify(JSON.parse(ms.slice(0,-1)+',"k7":"again","new":1}')).length);
const rows=JSON.parse('[{"a":1,"b":2},{"a":1,"b":2,"c":3},{"a":1,"c":3},{"b":1,"a":2},{"a":1}]');
for(const r of rows){r.z=1;r.a="x";r.q1=1;r.q2=2;r.q3=3;delete r.b;
log.push(JSON.stringify(r))}
for(const s of ["\u{0e08}a\n\u{0e33}","abcdefgh\"ijklmnop\\q\u{e9}\"","\u{1F600}\u{1F600}","a".repeat(7)+"\n"+"b".repeat(8)+"\n"+"c".repeat(9)+"\u{0e08}\t"+"d".repeat(40)]){log.push(JSON.stringify(s),JSON.stringify(s+s[0]),JSON.stringify(s.slice(0,-1)),JSON.stringify({[s]:s}),Buffer.from(s).toString("hex"),Buffer.from(s.repeat(9)+s).toString("hex"));
const b=Buffer.alloc(41);
log.push(b.write(s.repeat(5)),b.toString("hex"))}
module.exports = log.join("\n");
