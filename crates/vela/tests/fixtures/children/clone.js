const v8=require('v8');const {isDeepStrictEqual}=require('util');const a={n:1,u:undefined,b:10n,nan:NaN,z:-0,d:new Date(5),r:/a/gi,m:new Map([[{k:1},new Set([1,'x'])]]),t:new Uint16Array([1,2]),arr:[1,,3],$t:'undef',e:new RangeError('bad',{cause:{q:1}})};a.self=a;a.same=a.m;
const c=v8.deserialize(v8.serialize(a));console.log(c.self===c,c.same===c.m,c.b,Object.is(c.z,-0),Object.is(c.nan,NaN),c.r,c.t,c.arr,1 in c.arr,c.$t,c.e instanceof RangeError,c.e.cause,'u' in c,c.d.getTime(),[...c.m][0]);
console.log(v8.deserialize(v8.serialize(new Date(NaN))),v8.deserialize(v8.serialize(Object('s'))));
