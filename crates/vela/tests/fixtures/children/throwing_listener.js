const {fork}=require('child_process');
if(process.argv[2]){process.on('uncaughtException',e=>process.send('caught '+e.message));process.on('message',m=>{if(m==='x')throw new Error('boom');process.send(m);process.disconnect()})}
else{const c=fork(__filename,['c']);c.on('message',m=>console.log(m));c.on('exit',x=>console.log('exit',x));c.send('x');c.send('after')}
