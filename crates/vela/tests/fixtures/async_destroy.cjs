const ah=require('async_hooks');const fs=require('fs');const log=(...a)=>fs.writeSync(1,a.join(' ')+'\n');
const mine=new Set();
const h=ah.createHook({init(id,t){if(t==='R'||t==='Timeout'||t==='Immediate'||t==='PROMISE'){mine.add(id);names.set(id,t+[...mine].length)}},destroy(id){if(mine.has(id))log('destroy',names.get(id))}});const names=new Map();h.enable();
const r=new ah.AsyncResource('R');
setImmediate(()=>log('immediate'));
log(r.emitDestroy()===r);log('sync');try{r.emitDestroy();log('twice ok')}catch(e){log(e.name,e.code)}
process.nextTick(()=>log('tick'));queueMicrotask(()=>log('micro'));
const r2=new ah.AsyncResource('R',{requireManualDestroy:true});
r2.runInAsyncScope(()=>log('res',ah.executionAsyncResource()===r2,ah.executionAsyncId()===r2.asyncId()));
setTimeout(()=>{setTimeout(()=>{log('later');const q=new ah.AsyncResource('R');q.emitDestroy();then();process.on('exit',()=>log('exit'));process.on('beforeExit',()=>log('beforeExit'))},20)},20);
log(ah.asyncWrapProviders.PROMISE, Object.isFrozen(ah.asyncWrapProviders), Object.getPrototypeOf(ah.asyncWrapProviders));
// Collected, unless destroyed or told not to: as many as Node's.
{ const dead = new Set(), all = [], manual = [], done = [];
  const hook = ah.createHook({ destroy(id) { dead.add(id); } }).enable();
  const make = (list, options, end) => [1].map(() => { for (let i = 0; i < 100; i++) { const r = new ah.AsyncResource('G', options); if (end) r.emitDestroy(); list.push(r.asyncId()); } });
  make(all); make(manual, { requireManualDestroy: true }); make(done, {}, true);
  globalThis.then = () => setTimeout(() => { gc(); setTimeout(() => { hook.disable();
    const count = (list) => list.filter((id) => dead.has(id)).length;
    log('collected', count(all) > 90, count(manual), count(done)); }, 5); }, 5); }
ah.createHook({ init() { log('this', this instanceof ah.createHook({}).constructor); this.disable(); } }).enable();
new ah.AsyncResource('T');
