// Direct `eval`s in classic scripts, whose `var`s are the global object's.
const vm=require('vm');const run=(c)=>{try{console.log(vm.runInThisContext(c))}catch(e){console.log(e.name+': '+e.message)}};
run('var gg=1;let gl=2;function gf(){return eval("gg+gl")};gf()');
run('eval("var ge=3;function gef(){return 4};let gel=5");[globalThis.ge,globalThis.gef(),typeof gel,delete ge,typeof ge].join()');
run('eval("var gl=3")');
run('{let q=1;eval("q=5");q}');
run('new Function("a","return eval(\'a+1\')")(4)');
run('(0,eval)("let z=3;eval(\'z\')")');
run('eval("this===globalThis")');
run('typeof eval("(function(){return new.target})")');
run('eval("new.target")');
const c=vm.createContext({x:3});try{console.log(vm.runInContext('let k=2;(function(){let j=1;return eval("x+=1;var r=x+k+j;r")})()',c),c)}catch(e){console.log(e.message)}
try{vm.runInContext('eval("1")',vm.createContext({},{codeGeneration:{strings:false}}))}catch(e){console.log(e.name,e.message)}
console.log(vm.runInNewContext('var e2=eval;let l=1;[eval("l"),(function(){let l=2;return eval("l")+e2("l")})()]'));
