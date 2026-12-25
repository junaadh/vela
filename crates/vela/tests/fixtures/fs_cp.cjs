// What cpSync and cp say of copies that cannot be made, with and without a filter, and what
// links, modes and times become.
const fs=require('fs'),p=require('path'),os=require('os');const d=fs.mkdtempSync(p.join(fs.realpathSync(os.tmpdir()),'cpe-'));
const j=(...a)=>p.join(d,...a);const show=e=>console.log(e.name,'|',e.constructor.name,'|',e.code,'|',e.message.replaceAll(d,'D'),'|',JSON.stringify(Object.fromEntries(Object.getOwnPropertyNames(e).filter(k=>k!=='stack'&&k!=='message').map(k=>[k,e[k]]))).replaceAll(d,'D'));
const t=(name,...a)=>{process.stdout.write(name+' ');try{fs.cpSync(...a);console.log('ok')}catch(e){show(e)}};
const mk=(...a)=>fs.mkdirSync(j(...a),{recursive:true});const w=(...a)=>fs.writeFileSync(j(...a),'x');const R={recursive:true};
mk('a/s');w('a/f');w('a/s/g');mk('b/s');w('b/s/g');t('nested eexist',j('a'),j('b'),{...R,force:false,errorOnExist:true});t('nested skip',j('a'),j('b'),{...R,force:false});
mk('l1/x/y');fs.symlinkSync(j('l1/x'),j('l1/ln'));mk('l2');fs.symlinkSync(j('l1/x/y'),j('l2/ln'));t('link inside',j('l1'),j('l2'),R);
mk('m1/x/y');fs.symlinkSync(j('m1/x/y'),j('m1/ln'));mk('m2');fs.symlinkSync(j('m1/x'),j('m2/ln'));t('link over',j('m1'),j('m2'),R);
mk('n1');fs.symlinkSync('nowhere',j('n1/ln'));mk('n2');w('n2/ln');t('link onto file',j('n1'),j('n2'),R);t('dangling new',j('n1'),j('n3'),R);console.log(fs.readlinkSync(j('n3/ln')).replace(d,'D'));t('dangling again',j('n1'),j('n3'),R);
mk('o1');fs.symlinkSync('nowhere',j('o1/ln'));t('verbatim',j('o1'),j('o2'),{...R,verbatimSymlinks:true});console.log(fs.readlinkSync(j('o2/ln')));t('verbatim again',j('o1'),j('o2'),{...R,verbatimSymlinks:true});
mk('q1');w('q1/f');fs.chmodSync(j('q1/f'),0o000);t('unreadable',j('q1'),j('q2'),R);fs.chmodSync(j('q1/f'),0o644);
mk('r1/s');w('r1/s/f');fs.chmodSync(j('r1/s/f'),0o640);fs.chmodSync(j('r1/s'),0o750);fs.utimesSync(j('r1/s/f'),1000,2000);fs.utimesSync(j('r1/s'),1000,3000);t('stamps',j('r1'),j('r2'),{...R,preserveTimestamps:true});console.log(['s','s/f'].map(x=>{const s=fs.statSync(j('r2',x));return (s.mode&0o777).toString(8)+' '+s.mtimeMs}).join());
t('dangling src',j('n1/ln'),j('z'));t('link src',j('l1/ln'),j('z'));t('link src R',j('l1/ln'),j('z'),R);console.log(fs.lstatSync(j('z')).isSymbolicLink());t('dangling deref',j('n1/ln'),j('zz'),{dereference:true});
w('ov1');w('ov2');fs.chmodSync(j('ov1'),0o600);t('override',j('ov1'),j('ov2'));console.log((fs.statSync(j('ov2')).mode&0o777).toString(8));t('override excl',j('ov1'),j('ov2'),{mode:1});t('deep dest',j('ov1'),j('p/q/r'));
const ta=async(name,...a)=>{try{await fs.promises.cp(...a);console.log('async',name,'ok')}catch(e){process.stdout.write('async '+name+' ');show(e)}};
(async()=>{require('child_process').spawnSync('mkfifo',[j('fi')]);mk('f1/s');require('child_process').spawnSync('mkfifo',[j('f1/s/ff')]);await ta('fifo',j('fi'),j('fo'));await ta('nested fifo',j('f1'),j('f2'),R);await ta('eexist',j('a'),j('b'),{...R,force:false,errorOnExist:true});await ta('new',j('a'),j('b9'),R);await ta('dangling',j('n1'),j('n9'),R);console.log(fs.readlinkSync(j('n9/ln')).replace(d,'D'));await ta('deref dangling',j('n1'),j('n10'),{...R,dereference:true});
mk('un');w('un/f');fs.chmodSync(j('un/f'),0);await ta('unreadable',j('un'),j('un2'),R);await ta('stamps',j('r1'),j('r9'),{...R,preserveTimestamps:true});console.log(['s','s/f'].map(x=>{const s=fs.statSync(j('r9',x));return (s.mode&0o777).toString(8)+' '+s.mtimeMs}).join());fs.rmSync(d,{recursive:true,force:true});})();
