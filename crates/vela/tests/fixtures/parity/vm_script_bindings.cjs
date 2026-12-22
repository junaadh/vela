// A script's var and function bindings: configurable on a contextified sandbox (V8 keeps
// the fixed binding behind the interceptor), fixed on an uncontextified global.
const vm = require('vm');
const out = [];
const flags = (o, k) => { const d = Object.getOwnPropertyDescriptor(o, k); return [d.writable, d.enumerable, d.configurable].join('/'); };
const c = vm.createContext({});
vm.runInContext('var foo = 1; function bar() {}', c);
out.push('contextified ' + flags(c, 'foo') + ' ' + flags(c, 'bar'));
let redeclared;
try { vm.runInContext('let foo = 2; foo', c); redeclared = 'ok'; } catch (e) { redeclared = e.name; }
out.push('let after var ' + redeclared);
const u = vm.createContext(vm.constants.DONT_CONTEXTIFY);
vm.runInContext('var foo = 1; function bar() {}', u);
out.push('uncontextified ' + flags(u, 'foo') + ' ' + flags(u, 'bar'));
try { vm.runInContext('let foo = 2', u); redeclared = 'ok'; } catch (e) { redeclared = e.name; }
out.push('let after var ' + redeclared);
module.exports = out.join('\n');
