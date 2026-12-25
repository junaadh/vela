// A vm.Script is compiled once: each run has names and temporaries of its own.
const vm=require('vm');
const texts = ['1','"use strict"; 5','"use strict"','var x=1','var x=1; function f(){return x}','x=2; x','let k=1','if(1){3}','for (var i=0;i<2;i++) i',
'class A { #p = n; get(){ return this.#p } static #s = n; static s(){ return A.#s } }; const o = new A; () => [o.get(), A.s(), #p in o]'.replace(', #p in o',''),
'const {a, b:[c, d=n], ...rest} = {a:n, b:[1], e:3}; () => [a, c, d, rest]', 'let gen = function*(){ yield n; yield* [1,2] }; () => [...gen()]',
'const tag = (s) => s; const t = () => tag`a${n}b`; () => t() === t()', 'for (const q of [n]) { var fn = () => q } fn', 'var [m, ...r] = [n, n+1]; () => [m, r]',
'const s = Symbol("z"); const ob = {[s]: n, get g(){return n}, async am(){return n}}; () => [ob[s], ob.g]', 'try { throw n } catch (e) { var h = () => e } h', 'switch (n) { case n: let sw = n; var ss = () => sw } ss',
'lbl: for (let z = 0; z < 3; z++) { for (const y of [1]) continue lbl } 7', 'n ?? 4', 'var fnn = function inner(){ return typeof inner + n }; fnn', '(() => { let u = n; return () => u++ })()', 'enumVal = n; () => enumVal', 'n; var w = 1', 'if (n) { function blk(){ return n } } blk',
'class B extends (class { constructor(){ this.b = n } }) { x = this.b } () => new B().x', 'eval("1;var ev = n; ev")', 'with ({wx: n}) { var wf = () => wx } wf', 'do { n } while (false)', 'let dd = 1; { let dd = n; var de = () => dd } de'];
const show = (v) => { try { return typeof v === 'function' ? require('util').inspect(v()) : require('util').inspect(v); } catch (e) { return e.name + ': ' + e.message; } };
for (const t of texts) { try { const s = new vm.Script(t); const got = [1, 2, 3].map((n) => { try { return s.runInContext(vm.createContext({ n })); } catch (e) { return e.name + ': ' + e.message; } }); console.log(JSON.stringify(t), got.map(show).join(' | ')); } catch (e) { console.log(t, e.message); } }
