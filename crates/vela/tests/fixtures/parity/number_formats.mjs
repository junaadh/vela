// `toFixed`, `toExponential` and `toPrecision`.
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
for(const x of [0,-0,1,0.5,1.5,2.5,25,35,1.25,1.35,123.456,-1.45,1e21,1.7976931348623157e308,5e-324,0.000001,0.0000001,1234567,NaN,Infinity,-Infinity,0.1,1e-7,99.99,999999]) { t('exp '+x,()=>x.toExponential()); for(const d of [undefined,0,1,2,5,20,50,100]) { t('exp '+x+' '+d,()=>x.toExponential(d)); t('prec '+x+' '+d,()=>x.toPrecision(d)); } t('fix '+x,()=>x.toFixed(1)); }
for(const d of [-1,101,'2',NaN,null]) { t('range exp '+d,()=>(1.5).toExponential(d)); t('range prec '+d,()=>(1.5).toPrecision(d)); t('nan exp '+d,()=>NaN.toExponential(d)); t('nan prec '+d,()=>NaN.toPrecision(d)); }
t('this exp',()=>Number.prototype.toExponential.call('1')); t('this prec',()=>Number.prototype.toPrecision.call('1'));
t('fixed obj',()=>(1.256).toFixed({valueOf(){return 2}}));
out.join("\n");
