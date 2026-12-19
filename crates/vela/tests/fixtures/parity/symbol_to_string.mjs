// A symbol converts to a string only in `String(symbol)`.
const out = [];
const t = (name, f) => {
  let shown;
  try {
    const value = f();
    shown = Object.is(value, -0) ? "-0" : typeof value === "string" || (typeof value === "object" && value !== null) ? JSON.stringify(value) : String(value);
  } catch (error) {
    shown = error.name;
  }
  out.push(name + " => " + shown);
};
const y=Symbol('s'), bad={toString(){return y}};
for(const [n,v] of [['symbol',y],['object',bad],['boxed',Object(y)]]) for(const [m,f] of Object.entries({
 String:v=>String(v),newString:v=>new String(v)+'',replace:v=>'a'.replace('a',v),replace1:v=>'a'.replace(v,'b'),replaceAll:v=>'a'.replaceAll('a',v),fnReplace:v=>'a'.replace('a',()=>v),reReplace:v=>'a'.replace(/a/,v),reFnReplace:v=>'a'.replace(/a/,()=>v),split:v=>'a'.split(v),match:v=>'a'.match(v),search:v=>'a'.search(v),indexOf:v=>'a'.indexOf(v),lastIndexOf:v=>'a'.lastIndexOf(v),includes:v=>'a'.includes(v),startsWith:v=>'a'.startsWith(v),endsWith:v=>'a'.endsWith(v),padStart:v=>'a'.padStart(3,v),concat:v=>'a'.concat(v),localeCompare:v=>'a'.localeCompare(v),normalize:v=>'a'.normalize(v),raw:v=>String.raw({raw:[v]}),raw2:v=>String.raw({raw:['a','b']},v),join:v=>[v].join(),sep:v=>[1,2].join(v),sort:v=>[v,v].sort().length,test:v=>/a/.test(v),exec:v=>/a/.exec(v),RegExp:v=>new RegExp(v),flags:v=>new RegExp('a',v),parse:v=>JSON.parse(v),Symbol:v=>Symbol(v),For:v=>Symbol.for(v),Function:v=>Function(v),parseInt:v=>parseInt(v),parseFloat:v=>parseFloat(v),Number:v=>Number(v),date:v=>Date.parse(v),newDate:v=>new Date(v),Error:v=>new Error(v),encode:v=>encodeURIComponent(v),thisSlice:v=>String.prototype.slice.call(v,0),tsJoin:v=>new Uint8Array(2).join(v),BigInt:v=>BigInt(v),template:v=>`${v}`,repeat:v=>'a'.repeat(v),escape:v=>escape(v),toFixed:v=>(1).toFixed(v),errName:v=>{const e=new Error('x');e.name=v;return e.toString()}})) t(n+' '+m,()=>f(v));
out.join("\n");
