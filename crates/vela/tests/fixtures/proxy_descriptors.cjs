// What a proxy's `defineProperty` and `getOwnPropertyDescriptor` traps may say of a property,
// against what the target has.
const base=[undefined,{value:1,writable:true,enumerable:true,configurable:true},{value:1,writable:true,enumerable:true,configurable:false},{value:1,writable:false,enumerable:true,configurable:false},{get:f1,set:undefined,enumerable:true,configurable:false},{get:f1,set:undefined,enumerable:true,configurable:true}];
function f1(){} function f2(){}
const descs=[{value:1},{value:2,writable:true,enumerable:true,configurable:true},{value:2,writable:true,enumerable:true,configurable:false},{value:1,writable:false,enumerable:true,configurable:false},{value:2,writable:false,enumerable:true,configurable:false},{value:1,writable:true,enumerable:false,configurable:false},{get:f1,enumerable:true,configurable:false},{get:f2,enumerable:true,configurable:false},{set:f2,configurable:false},{enumerable:false},{}, {configurable:false},{writable:false},{writable:false,configurable:false}];
for(const [i,b] of base.entries()) for(const open of [true,false]) for(const [j,d] of descs.entries()){
  const target={}; if(b) Object.defineProperty(target,'p',b); if(!open) Object.preventExtensions(target);
  const p=new Proxy(target,{defineProperty(){return true},getOwnPropertyDescriptor(){return d}});
  for(const [n,f] of [['define',()=>Object.defineProperty(p,'p',d)],['reflect',()=>Reflect.defineProperty(p,'p',d)],['get',()=>JSON.stringify(Object.getOwnPropertyDescriptor(p,'p'))]]){
    let r; try{ r=f(); r=typeof r==='object'?'ok':r }catch(e){ r=e.name+': '+e.message } console.log(i,open,j,n,r) } }
