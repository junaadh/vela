// node:vfs without --experimental-vfs is not there. The expected output is Node's.
for (const name of ['node:vfs', 'vfs']) {
  try { require(name); } catch (e) { console.log(e.code, e.message.split('\n')[0]); }
}
const { builtinModules, isBuiltin } = require('node:module');
console.log(builtinModules.includes('node:vfs'), isBuiltin('node:vfs'), process.getBuiltinModule('node:vfs'));
import('node:vfs').catch((e) => console.log(e.code, e.message));
