// Frames of what `eval` and `Function` make: their names, where they say they are, and their call sites.
const code=x=>x;const clean=s=>String(s).replaceAll(__dirname,'');
const show=(n,f)=>{try{f()}catch(e){console.log('--'+n+'\n'+clean(e.stack).split('\n').slice(1,5).join('\n'))}};
show('ind',()=>(0,eval)(code('throw new Error("i")')));
show('ind url',()=>(0,eval)(code('throw new Error("i")\n//# sourceURL=x/i.js')));
show('ind fn',()=>(0,eval)(code('(function k(){throw new Error("i")})()')));
show('ind anon',()=>(0,eval)(code('(()=>{throw new Error("i")})()')));
show('dir anon',()=>eval(code('(()=>{throw new Error("i")})()')));
show('dir var',()=>eval(code('var q=()=>{throw new Error("i")};q()')));
show('dir obj',()=>eval(code('var o={q(){throw new Error("i")}};o.q()')));
show('dir class',()=>eval(code('class A{constructor(){throw new Error("i")}};new A')));
show('ind nested',()=>(0,eval)(code('eval("throw new Error(1)")')));
show('ind nested2',()=>(0,eval)(code('(0,eval)("throw new Error(1)")')));
show('url nested',()=>eval(code('function z(){eval("throw new Error(1)")};z()\n//# sourceURL=w.js')));
show('F',()=>new Function(code('throw new Error("F")'))());
show('F call',()=>Function('a','b',code('throw new Error("F")'))());
show('F method',()=>{const o={m:new Function(code('throw new Error("F")'))};o.m()});
show('F named',()=>{const o=function(){}.constructor(code('throw new Error("F")'));o.name;o()});
show('F inner',()=>new Function(code('function g(){throw new Error("F")};g()'))());
show('F url',()=>new Function(code('throw new Error("F")\n//# sourceURL=ff.js'))());
show('F new',()=>new (new Function(code('throw new Error("F")')))());
show('F eval',()=>new Function(code('eval("throw new Error(1)")'))());
show('F in F',()=>new Function(code('new Function("throw new Error(1)")()'))());
show('F ctor',()=>Reflect.construct(Function,[code('throw new Error(1)')])());
show('F bad',()=>new Function(code('null.x'))());
show('ind reflect',()=>Reflect.apply(eval,null,[code('throw new Error(1)')]));
show('ind map',()=>['throw new Error(1)'].map(eval));
show('ts vm',()=>require('vm').runInThisContext('eval("throw new Error(1)")',{filename:'vv.js'}));
show('vm F',()=>require('vm').compileFunction('(()=>{throw new Error(1)})()',[],{filename:'q.js'})());
show('F sub',()=>{class X extends Function{};new X(code('throw new Error(1)'))()});
function shared(){return new Function(code('throw new Error("F")'))}
function shared2(){return new Function(code('throw new Error("F")'))}
show('sh1',()=>shared()());show('sh2',()=>shared2()());
for(const w of ['x y','(','let a;let a','null.x','await'])for(const g of [()=>(0,eval)(w),()=>new Function(w)()])show('bad '+w,g);
const p=Error.prepareStackTrace;Error.prepareStackTrace=(e,s)=>s.slice(0,3).map(c=>[c.isEval(),c.getEvalOrigin(),c.getFileName(),c.getScriptNameOrSourceURL(),c.getFunctionName(),c.getLineNumber(),c.getColumnNumber(),c.isToplevel(),c.getTypeName(),String(c)].join('|')).join('\n');
const st=(n,f)=>{let r;try{r=f().stack}catch(e){r=e.stack}console.log('=='+n+'\n'+clean(r))};
(function outer(){
st('dir',()=>eval(code('new Error(1)')));
st('dir url',()=>eval(code('new Error(1)\n//# sourceURL=a/b.js')));
st('dir url fn',()=>eval(code('(function r(){return new Error(1)})()\n//# sourceURL=a/b.js')));
st('url nested',()=>eval(code('eval("new Error(1)")\n//# sourceURL=a/b.js')));
st('nested url',()=>eval(code('eval("new Error(1)\\n//# sourceURL=a/b.js")')));
st('ind',()=>(0,eval)(code('new Error(1)')));
st('ind url',()=>(0,eval)(code('new Error(1)\n//# sourceURL=a/b.js')));
st('F',()=>new Function(code('return new Error(1)'))());
st('F url',()=>new Function(code('return new Error(1)\n//# sourceURL=a/b.js'))());
st('F inner',()=>new Function(code('return (function i(){return new Error(1)})()'))());
})();
