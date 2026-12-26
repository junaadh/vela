const f = ([a]) => a;
function g([a]) {}
function h(x,[a]) {}
function d(x, [a]=null) {}
function inner(x) { let [a] = x; }
function body() { const [a] = 5; }
function more([a=fn()]){}
function withRest([a],...args){}
class K { m([a]){} static s([a]){} set x([a]){} constructor([a]){} }
const o = { m([a]){}, set x([a]){} };
function nested({ x: [a] }){}
function empty([]){}
function err(a, {x}, [b]) {}
function slow(x,[a=fn()]){}
function hold([a]){return arguments}
function init([x]=5){}
for (const run of [()=>f(5),()=>g(5),()=>h(5,5),()=>d(5),()=>inner(5),()=>body(),()=>more(5),()=>withRest(5),()=>K.prototype.m(5),()=>K.s(5),()=>K.prototype.x=5,()=>new K(5),()=>o.m(5),()=>o.x=5,()=>nested({x:5}),()=>empty(5),()=>err(5,{},5),()=>slow(5,5),()=>hold(5),()=>init()]) {
  try {run()} catch(e){ console.log(e.stack.split('\n')[1].replace(/^.*array_pattern_positions.cjs/,'pos')) }
}
function side(x){ let [a=foo()] = x; }
function simple(o){ const [a]=o.x; }
function separated( /* comment */  [a] ) {}
function multiline(
  [x]
) {}
function alt({a,b}, [c]) {}
for (const run of [()=>side(9),()=>simple({x:5}),()=>separated(5),()=>multiline(5),()=>alt({},5)]) {
  try {run()} catch(e){ console.log(e.stack.split('\n')[1].replace(/^.*array_pattern_positions.cjs/,'pos')) }
}
