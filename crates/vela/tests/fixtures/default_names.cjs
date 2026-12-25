// A function or class that is a pattern's default is named as what it gives a value.
let m,f,g;
({m = class {}, f = () => 1, g = function(){}} = {});
console.log(m.name,f.name,g.name);
[m = class {}, f = () => 1] = [];
console.log(m.name,f.name);
({q:m = class {}} = {});
console.log(m.name);
let {z = class {}} = {};
console.log(z.name);
let [y = class {}] = [];
console.log(y.name);
const o={};
({q:o.p = class {}} = {});
console.log(o.p.name==='');
(m) = class {};
console.log(m.name==='');
(function(a = () => 1, {b = () => 1, c: [d = class { static x = 1 }] = []} = {}, ...[e = function(){}]){ console.log(a.name,b.name,d.name,e.name) })();
for (const {k = () => 1} of [{}]) console.log(k.name);
with({w:1}){ w = () => 1;
console.log(w.name) } let r;
for ([r = () => 1] of [[]]) console.log(r.name);
let {p1 = (() => 1)} = {};
console.log(p1.name);
try { throw {} } catch ({ce = () => 1}) { console.log(ce.name) } let {__proto__: pp = class{}} = Object.create(null);
console.log(pp.name);
let {ns = class { static name = 'own' }} = {};
console.log(ns.name)