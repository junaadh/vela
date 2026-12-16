process.on('uncaughtException',e=>console.log('caught',e.message));
setTimeout(()=>{ setImmediate(()=>console.log('imm')); process.nextTick(()=>console.log('tick')); Promise.resolve().then(()=>console.log('micro')); throw new Error('b')},5);setTimeout(()=>console.log('late'),50)
