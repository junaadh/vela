// Errors of the code of a direct `eval`: their messages, and where their frames say it is.
const code=x=>x;const show=(n,f)=>{try{f()}catch(e){console.log(n+'\n'+e.stack.split('\n').slice(0,4).join('\n').replaceAll(__dirname,''))}};
class K{m(){eval(code('throw new Error("m")'))} static s(){eval(code('throw new Error("s")'))} constructor(x){if(x)eval(code('throw new Error("c")'))} get g(){return eval(code('null.x'))}}
show('m',()=>new K().m());show('s',()=>K.s());show('c',()=>new K(1));show('g',()=>new K().g);
show('nested',()=>eval(code('eval("\\n throw new Error(1)")')));
show('fn',()=>{const o={k(){eval(code('(function inner(){ undefinedName })()'))}};o.k()});
show('cb',()=>eval(code('[1].forEach(function cb(){throw new Error("cb")})')));
show('call',()=>{let u;eval(code('u()'))});show('call2',()=>{let u={};eval(code('u.v()'))});show('prop',()=>{let u;eval(code('u.v'))});
show('const',()=>{const c=1;eval(code('\n  c = 2'))});
show('new',()=>{let u=1;eval(code('new u'))});
show('iter',()=>{let u=1;eval(code('[...u]'))});
show('destr',()=>{let u;eval(code('var {a}=u'))});
show('url',()=>eval(code('throw new Error("u")\n//# sourceURL=webpack://a/b.js')));
const e=eval(code('new Error("made")'));console.log(e.stack.split('\n')[1].replaceAll(__dirname,''));
Error.prepareStackTrace=(e,s)=>s.slice(0,2).map(c=>[c.isEval(),c.getEvalOrigin(),c.getFileName(),c.getScriptNameOrSourceURL(),c.getFunctionName(),c.getLineNumber()].join()).join('\n');
(function outer(){let e=eval(code('new Error("p")'));console.log(String(e.stack).replaceAll(__dirname,''))})();
