// Direct `eval`s in an ES module: strict code, which sees the imports too.
import path,{sep as s} from 'node:path';import * as ns from 'node:path';
const code=x=>x;let a=1;export let live=2;export const fixed=3;function f(){return 'f'}
const t=(n,f)=>{let r;try{r=f()}catch(e){r=e.name+': '+e.message}console.log(n,typeof r==='function'?'fn':JSON.stringify(r))};
t('imports',()=>eval(code('typeof path.join+s+typeof ns.sep')));
t('assignimport',()=>{eval(code('s=1'))});
t('live',()=>{eval(code('live=9;a=5'));return [live,a]});
t('fixed',()=>{eval(code('fixed=9'))});
t('strict',()=>eval(code('(function(){return this})()')));
t('var',()=>{eval(code('var q=1'));return typeof q});
t('this',()=>typeof eval(code('this')));
t('meta',()=>eval(code('import.meta')));
t('f',()=>eval(code('f=3;f')));
t('tl',()=>eval(code('typeof exports+typeof require')));
t('defer',()=>{const g=()=>eval(code('later'));let later=1;return g()});
console.log(await eval(code('import("node:path").then((m) => m.sep)')));
t('stack',()=>{try{eval(code('(function k(){throw new Error("x")})()'))}catch(e){return e.stack.split('\n').slice(0,4).join('|').replaceAll(import.meta.dirname,'')}});
