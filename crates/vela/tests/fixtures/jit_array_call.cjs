const out=[];
const show=a=>JSON.stringify(a)+' '+a.length+' '+(a instanceof Array)+' '+(0 in a)+' '+(Object.getPrototypeOf(a)===Array.prototype);
const A=Array;class Sub extends Array{}
for(let r=0;r<3000;r++){const o=[Array(3),Array(0),Array(),Array(1,2),Array('3'),A(2),Array.call(null,2),Array.apply(null,[1,2,3]),new Array(2),new Sub(3),Reflect.construct(Array,[2],Sub),...[2,3].map(n=>Array(n))];
if(r%1000===0){out.push(o.map(show).join(';'));for(const bad of [-1,1.5,NaN,2**32])try{Array(bad);out.push('no')}catch(e){out.push(e.constructor.name+' '+e.message)}out.push(Array(-0).length,Array(20000).length, Array(2**31).length)}}
console.log(out.join('\n'));
