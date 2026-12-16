const {Worker,isMainThread,parentPort}=require('worker_threads');
if(isMainThread){const w=new Worker(__filename);w.on('message',m=>console.log('got',m));w.on('exit',c=>console.log('exit',c));w.postMessage('hi')}
else parentPort.on('message',m=>{parentPort.postMessage(m+'!');parentPort.close()})
