// The paths cpSync refuses, with Node's own walk and with a filter's.
const fs=require('fs'),p=require('path'),os=require('os');const d=fs.mkdtempSync(p.join(fs.realpathSync(os.tmpdir()),'cpe-'));
const j=(...a)=>p.join(d,...a);fs.mkdirSync(j('dir/sub'),{recursive:true});fs.writeFileSync(j('file'),'x');fs.writeFileSync(j('dir/f'),'x');fs.mkdirSync(j('d2'));fs.symlinkSync(j('dir'),j('d2/ln'));
fs.mkdirSync(j('occ'));fs.writeFileSync(j('occ/sub'),'x');require('child_process').spawnSync('mkfifo',[j('fifo')]);fs.mkdirSync(j('withfifo'));require('child_process').spawnSync('mkfifo',[j('withfifo/ff')]);fs.writeFileSync(j('withfifo/g'),'x');fs.mkdirSync(j('od'));fs.mkdirSync(j('od/f'));
fs.mkdirSync(j('src4'));fs.symlinkSync('sub4',j('src4/l'));fs.mkdirSync(j('src4/sub4'));
let n=0;const t=(name,...a)=>{try{const r=fs.cpSync(...a);console.log(name,'ok')}catch(e){console.log(name,'|',e.name,'|',e.constructor.name,'|',e.code,'|',e.message.replaceAll(d,'D'),'|',JSON.stringify(Object.fromEntries(Object.getOwnPropertyNames(e).filter(k=>k!=='stack'&&k!=='message').map(k=>[k,e[k]]))).replaceAll(d,'D'))}};
const f={filter:()=>true};
for(const [m,x] of [['',{}],['js ',f]]){n++;
t(m+'same',j('file'),j('file'),x);t(m+'dir-nondir',j('dir'),j('file'),{recursive:true,...x});t(m+'nondir-dir',j('file'),j('dir'),x);t(m+'self',j('dir'),j('dir/x'),{recursive:true,...x});
t(m+'self-link',j('dir'),j('d2/ln/c'),{recursive:true,...x});t(m+'self-link-norec',j('dir'),j('d2/ln/c'),x);t(m+'norec',j('dir'),j('new'),x);t(m+'nested dir-nondir',j('dir'),j('occ'),{recursive:true,...x});t(m+'nested nondir-dir',j('dir'),j('od'),{recursive:true,...x});
t(m+'fifo',j('fifo'),j('ff'),x);t(m+'nested fifo',j('withfifo'),j('wf'+n),{recursive:true,...x});try{console.log(fs.readdirSync(j('wf'+n)).join())}catch(e){console.log(e.code)}
t(m+'missing',j('none'),j('q'),x);t(m+'missing deref',j('none'),j('q'),{dereference:true,...x});t(m+'eexist',j('file'),j('dir/f'),{force:false,errorOnExist:true,...x});t(m+'eexist dir',j('dir'),j('d2'),{force:false,errorOnExist:true,recursive:true,...x});
t(m+'link',j('src4'),j('dst4'),{recursive:true,...x});t(m+'link again',j('src4'),j('dst4'),{recursive:true,...x});try{console.log(fs.readlinkSync(j('dst4/l')).replace(d,'D'))}catch(e){console.log(e.code)}fs.rmSync(j('dst4'),{recursive:true,force:true});}
fs.rmSync(d,{recursive:true,force:true});