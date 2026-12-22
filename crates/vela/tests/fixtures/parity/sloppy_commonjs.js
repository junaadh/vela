// No "use strict", no require/module/exports and no module syntax: Node runs this as
// sloppy CommonJS.
const out = [];
function plainThis() { return this === globalThis; }
out.push('this ' + plainThis());
implicitGlobal = 5;
out.push('implicit ' + typeof globalThis.implicitGlobal);
out.push('delete ' + delete Object.prototype + ' ' + delete [].length);
const frozen = Object.freeze({ p: 1 });
frozen.p = 2;
out.push('frozen ' + frozen.p);
out.push('octal ' + 010);
const indirect = eval;
out.push('indirect this ' + (indirect('this') === globalThis));
indirect('var fromEval = 1; let lexical = 2; function fnFromEval() {}');
out.push('indirect var ' + typeof globalThis.fromEval + ' ' + typeof globalThis.fnFromEval + ' ' + typeof globalThis.lexical);
indirect('"use strict"; var strictEval = 1;');
out.push('strict indirect ' + typeof globalThis.strictEval);
out.push('Function this ' + (Function('return this')() === globalThis));
out.push('Function strict ' + Function('"use strict"; return this')());
let threw = '';
try { Function('eval', '"use strict";'); } catch (e) { threw = e.name; }
out.push('strict param ' + threw);
globalThis.__sloppyResult = out.join('\n');
