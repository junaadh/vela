const d=Date.UTC(2024,2,5,15,7,9);
const t=(n,f)=>{try{console.log(n,f())}catch(e){console.log(n,'!!',e.name+': '+e.message)}};
for(const l of ['en-US-u-hc-h23','en-US-u-hc-h12','en-US-u-hc-h11','en-US-u-hc-h24','en-US-u-hc-zz','en-US-u-nu-arab','en-US-u-nu-latn','en-US-u-nu-thai','en-US-u-nu-fullwide','en-US-u-nu-hanidec','en-US-u-nu-bogus','en-US-u-nu-native','en-US-u-ca-buddhist-hc-h23-nu-thai','en-US-u-nu-thai-hc-h23','en-US-u-hc-h23-x-a','en-US-u-hc','en-US-u-foo-hc-h23'])
 for(const o of [{},{hour:'numeric'},{hour:'numeric',hourCycle:'h12'},{hour:'numeric',hourCycle:'h23'},{hour:'2-digit',minute:'2-digit',hour12:true},{hour:'numeric',hour12:false},{timeStyle:'medium'},{dateStyle:'short',numberingSystem:'arab'},{numberingSystem:'latn'}])
  t(l+' '+JSON.stringify(o),()=>{const f=new Intl.DateTimeFormat(l,{timeZone:'UTC',...o});const r=f.resolvedOptions();return [f.format(d),r.locale,r.hourCycle,r.hour12,r.numberingSystem].join(' ; ')});
