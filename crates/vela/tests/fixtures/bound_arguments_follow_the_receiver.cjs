function F(a,b,c){this.sum=a+b+c;}
const events = [];
const obj = {};
const bound = F.bind(obj,1,2);
bound(3);
console.log(obj.sum, new bound(4).sum, bound.length, bound.name);
Object.defineProperty(F,'length',{get(){events.push('length');return 4.5;}});
Object.defineProperty(F,'name',{get(){events.push('name');return 'G';}});
const p = new Proxy(F,{getPrototypeOf(t){events.push('proto');return Reflect.getPrototypeOf(t);}});
const b = p.bind(null,1,2,3);
console.log(events.join(), b.name, b.length, new b().sum);
const args=Array.from({length:35},(_,i)=>i);
console.log(((...xs)=>xs.join()).bind(null,...args)(42));
