// Flags: --experimental-vm-modules --js-source-phase-imports
// `vm.SourceTextModule` and `vm.SyntheticModule`: linking, statuses, namespaces, errors, contexts.
const vm=require('vm');const {SourceTextModule:M,SyntheticModule:Y}=vm;
const t = (n, f) => {
  try {
    console.log(n, 'ok', f());
  } catch (e) {
    console.log(n, e.name, e.code, e.message, String(e.stack).split('\n').length > 1);
  }
};
const foo=new M('export default 5'); foo.linkRequests([]);const bar=new M('export default 6');bar.linkRequests([]);
t('mismatch',()=>new M('import a from "foo"; import source F from "foo";').linkRequests([foo,bar]));
t('unlinked none',()=>new M('export const a=1',{identifier:'xx'}).instantiate());
t('unlinked',()=>new M('import "b"; import "c"',{identifier:'xx'}).instantiate());
t('syntax',()=>new M('let a = ;\n',{identifier:'xx'}));
t('syntax2',()=>new M('\n  let a; let a;',{identifier:'xx',lineOffset:5,columnOffset:3}));
t('dupexp',()=>new M('export let a; export {a}',{identifier:'xx'}));
t('undefexp',()=>new M('export {zz}',{identifier:'xx'}));
t('srcphase',()=>{const m=new M('import source x from "y"',{identifier:'s1'});m.linkRequests([foo]);m.instantiate();});
t('noexport',()=>{const m=new M('\nimport {qq as z} from "y"',{identifier:'s1'});m.linkRequests([foo]);m.instantiate();});
t('noexport status',()=>{const m=new M('\nimport {qq as z} from "y"',{identifier:'s1'});m.linkRequests([foo]);try{m.instantiate()}catch{};return m.status});
t('star',()=>{const m=new M('export * from "y"; export * from "z"; export let own=1',{identifier:'s1'});m.linkRequests([foo,new Y(['p','q'],()=>{})]);m.instantiate();return Reflect.ownKeys(m.namespace)});
t('tdz',()=>{const m=new M('export let v=1; export function f(){return 7}; export class C{}; export var w=3; export default 9',{identifier:'s1'});m.linkRequests([]);m.instantiate();let r=[];for(const k of ['v','f','C','w','default'])try{r.push(k+':'+String(m.namespace[k]))}catch(e){r.push(k+' '+e.name+' '+e.message)};try{r.push(m.namespace.f())}catch(e){r.push(e.message)};return r});
t('synthetic undefined',()=>{const y=new Y(['p'],()=>{});const a=[y.status,y.namespace.p];y.setExport('p',3);return [...a,y.namespace.p]});
t('bad export',()=>{const y=new Y(['p'],()=>{});y.setExport('q',3)});
t('insp',()=>require('util').inspect(new M('1',{identifier:'zz'})));
t('insp2',()=>require('util').inspect(new Y(['p'],()=>{},{context:vm.createContext({a:1})})));
(async()=>{
 const run=async(src,o={},link=()=>foo)=>{const m=new M(src,{identifier:'r1',...o});const l=[];try{await m.link(link);const p=m.evaluate();l.push(m.status);l.push(await p);l.push(m.status)}catch(e){l.push(m.status, e.name, e.message, String(e.stack).split('\n')[1].replace(/\(.*/, ''))}return l};
 console.log(1,await run('throw new Error("x")'));
 console.log(2,await run('await 1; throw new Error("x")'));
 console.log(3,await run('await 1; globalThis.zz=typeof module + typeof require + typeof this'),globalThis.zz);
 const c=vm.createContext({console});
 console.log(4,await run('globalThis.q = 1; var hid = 2; w = typeof process; await 0; function f(){return typeof process + q} globalThis.r=f()',{context:c}),c.q,c.r,c.hid);
 console.log(5,await run('var w; w = typeof process; await 0; function f(){return typeof process + typeof Array + (globalThis === this)} globalThis.r=f()',{context:c}),c.r);
 console.log(6,await run('import v from "x"; globalThis.r=v; globalThis.meta=import.meta; globalThis.er=new Error("e").stack',{initializeImportMeta(m,mod){m.prop=mod.identifier}}),globalThis.r,globalThis.meta,globalThis.er.split('\n').slice(0,2));
 console.log(7,await run('globalThis.ns=await import("k")',{importModuleDynamically:async(s,m,a,p)=>{const y=new Y(['z'],function(){this;y.setExport('z',s+m.identifier+JSON.stringify(a)+p)});await y.link();await y.evaluate();return y}}),globalThis.ns);
 console.log(8,await run('import source x from "y"'));
 console.log(9,await run('await import.source("y")',{importModuleDynamically:()=>foo}));
})().catch(e=>console.log('REJ',e));
// Cycles, modules several others share, and what fails.
(async () => {
  const log = [];
  globalThis.log = log;
  const make = (name, source) => new M(`${source}; log.push('${name}')`, { identifier: name });
  const modules = {
    a: make('a', 'import { b } from "b"; import "c"; export const a = 1; export function late() { return b }'),
    b: make('b', 'import { a, late } from "a"; import { d } from "d"; export const b = d + 1; log.push(typeof late)'),
    c: make('c', 'import * as d from "d"; await 1; export const c = d.d'),
    d: make('d', 'export let d = 10; export const set = (v) => { d = v }'),
  };
  await modules.a.link((name) => modules[name]);
  console.log(Object.values(modules).map((m) => m.status), modules.a.hasAsyncGraph(), modules.d.hasAsyncGraph());
  const done = modules.a.evaluate();
  console.log(Object.values(modules).map((m) => m.status), log.join());
  await done;
  modules.d.namespace.set(20);
  console.log(log.join(), modules.a.namespace.late(), modules.d.namespace.d, modules.a.evaluate() === done);

  const bad = make('bad', 'throw new Error("bad")');
  const user = make('user', 'import "bad"');
  await user.link(() => bad);
  const [one, two] = [user.evaluate(), user.evaluate()];
  console.log(one === two, user.status, bad.status, await one.catch((e) => e.message), bad.error === user.error);
  const names = new Y(['default', 'a-b', 'x'], function() { names.setExport('a-b', 2); });
  names.setExport('default', 1);
  const reads = make('reads', 'import d, { "a-b" as ab, x } from "y"; log.push(d, ab, x)');
  await reads.link(() => names);
  await reads.evaluate();
  console.log(names.status, log.slice(-4), names.namespace);
  names.setExport('x', 3);
  console.log(names.namespace.x, require('vm').Module === vm.Module, new M('').createCachedData().length > 0);
  await import('vm').then((ns) => console.log(typeof ns.SourceTextModule, typeof ns.Module, typeof ns.SyntheticModule));
})();
