'use strict';
const sites = [];
function tag(parts,...args) {
  console.log(this?.key, Object.isFrozen(parts), Object.isFrozen(parts.raw),
    parts[0], parts.raw[0], args.join(), sites.indexOf(parts));
  sites[sites.length] = parts;
  return parts;
}
const obj = {key:'obj',get f(){console.log('get');return tag;}};
function run(i) { return obj.f`a\nb${(console.log('arg'),i)}!`; }
console.log(run(1) === run(2));
tag`a\nb${3}!`;
tag`\unicode`;
class A { f(s,x) {return tag.call(this,s,x);} }
class B extends A { key='B'; async go(i) { return super.f`super${await i}`; } }
(async()=>{const b=new B;console.log(await b.go(1) === await b.go(2));})();
const orig = Map.prototype.get, push = Array.prototype.push;
let result;
try {
  Map.prototype.get = Array.prototype.push = () => {throw Error('patched')};
  const read = s => s;
  for (let i=0;i<2;i++) result=read`patched`;
} finally { Map.prototype.get=orig;Array.prototype.push=push; }
console.log(result[0]);
