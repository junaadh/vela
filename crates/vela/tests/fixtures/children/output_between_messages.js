const {fork}=require('child_process');
if(process.argv[2]){process.send('a');const s='é漢😀'.repeat(20000);process.stdout.write(s);process.send({b:1});process.stdout.write('tail-no-newline');}
else{const c=fork(__filename,['x'],{silent:true});let n=[],o=[];c.on('message',m=>n.push(m));c.stdout.on('data',d=>o.push(d));c.on('close',()=>{const t=Buffer.concat(o).toString();console.log(JSON.stringify(n),t==='é漢😀'.repeat(20000)+'tail-no-newline',t.length)})}
