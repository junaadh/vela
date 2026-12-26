'use strict';
const lines = require('fs').readFileSync(__filename, 'utf8').split('\n');
// Each failure's place, marked in its line.
const show = (run) => {
  try { run(); console.log('none', run); } catch (e) {
    const [, line, column] = e.stack.split('\n').find((l) => l.includes(__filename)).match(/:(\d+):(\d+)\)?$/);
    console.log(e.message, '|', (lines[line - 1].slice(0, column - 1) + '@@' + lines[line - 1].slice(column - 1)).trim());
  }
};
const n = {}, g = () => n;
show(() => g().x.foo(1));
show(() => g().x.y);
show(() => g().x.foo());
show(() => g().x.ab());
show(() => g().x.a());
show(() => g().x.delete(1));
show(() => g().x.delete());
show(() => g().x.new());
show(() => g().x.if());
show(() => g().x.catch(1).then(2));
show(() => n?.x.foo(1));
show(() => n?.x.y);
show(() => n?.x.delete(1));
show(() => n?.x.y.z());
show(() => n?.x?.z.foo(1) ?? n.x.foo(1));
show(() => n.x.foo(1));
show(() => n.x.delete(1));
show(() => n.x.if(1));
show(() => g().x.foo(...[1]));
show(() => g().x.foo(g()));
show(() => g().foo(1));
show(() => g().delete(1));
show(() => (() => null)().foo(1));
show(() => g()
  .x
  .foo(1));
show(() => g()
  .x
  .catch(
    1));
show(() => g().x. foo(1));
show(() => g().x
  . foo(1));
show(() => g().x.foo (1));
show(() => g().x.foo/* */(1));
show(() => new (class {})().x.foo(1));
show(() => g()['x'].foo());
show(() => g()['x']['foo']());
show(() => (g()).x.foo(1));
show(() => (g().x).foo(1));
show(() => (g().x.foo)(1));
show(() => g``.x.foo(1));
show(() => g().x.\u0066oo(1));
show(() => g().x.naïve(1));
show(() => g().x.foo``);
show(() => { g().x.foo(1).bar(2); });
show(() => require('fs').nothing.foo(1));
