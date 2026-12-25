'use strict';
// The same text evaluated again: each run has bindings and a scope of its own.
const text = value => value;
const show = (name, f) => { try { console.log(name, f()); } catch (e) { console.log(name, String(e)); } };
const kept = n => eval(text('const k = n * 2; () => k + n'));
show('closures', () => { const all = [1, 2, 3].map(kept); return all.map(f => f()); });
const down = n => eval(text('n === 0 ? "end" : [n, down(n - 1), n]'));
show('recursion', () => JSON.stringify(down(3)));
const deep = n => eval(text('let m = n; if (n > 0) deep(n - 1); m'));
show('let', () => [deep(3), deep(1)]);
const objects = n => eval(text('({ n, list: [n], re: /x/g })'));
show('objects', () => { const [a, b] = [objects(1), objects(2)]; return [a.n, b.n, a.list === b.list, a.re === b.re]; });
const classes = n => eval(text('class A { static n = n; get() { return n; } } A'));
show('classes', () => { const [a, b] = [classes(1), classes(2)]; return [a === b, a.n, b.n, new a().get(), new b().get()]; });
show('loop', () => { const out = []; for (let i = 0; i < 3; i++) out.push(eval(text('() => i++'))); return out.map(f => [f(), f()]).join('|'); });
const tag = strings => strings;
const template = () => eval(text('tag`a`'));
show('template', () => template() === template());
const writes = n => { let x = n; eval(text('x += 1')); return x; };
show('writes', () => [writes(1), writes(5)]);
const dead = first => { if (first) return eval(text('typeof late')); const r = eval(text('late')); let late = 1; return r + late; };
show('dead zone', () => dead(false));
show('dead zone again', () => dead(true));
const thrown = n => eval(text('if (n) throw new Error("n" + n); n'));
show('throws', () => { const out = []; for (const n of [0, 1, 0, 2]) try { out.push(thrown(n)); } catch (e) { out.push(e.message, e.stack.split('\n')[1].replace(/\(eval at .*?\(.*?\), /, '(')); } return out.join(' '); });
const makes = n => eval(text('function* g() { yield n; yield n + 1; } [...g()]'));
show('functions', () => [makes(1), makes(5)].join('|'));
show('this', () => { const f = function () { return eval(text('this.v')); }; return [f.call({ v: 1 }), f.call({ v: 2 })]; });
show('arguments', () => { const f = function () { return eval(text('arguments.length + arguments[0]')); }; return [f(1), f(2, 3)]; });
class P { #p; constructor(p) { this.#p = p; } read() { return eval(text('this.#p')); } }
show('private', () => [new P(1).read(), new P(2).read()]);
show('generators', () => { const g = function* (n) { yield eval(text('n')); n++; yield eval(text('n')); }; const [a, b] = [g(1), g(5)]; return [a.next(), b.next(), a.next(), b.next()].map(r => r.value); });
// The same text and place, and another `eval`.
const through = (eval_, x) => (0, eval_)(text('typeof x'));
show('indirect', () => [through(eval, 1), eval(text('typeof show'))]);
for (const code of ['1', '1;', '{ 2 }', 'let q = 3', ';', '', 'if (0) 1', 'const { a, b = 2 } = { a: 1 }; a + b', 'try { 5 } finally { 6 }', 'lab: { 7; break lab; }', '"use strict"', '"use strict"; 8'])
  show(JSON.stringify(code), () => [eval(text(code)), eval(text(code))]);
new Function('text', 'show', `
  const sloppy = n => { eval(text('var v = n')); return v; };
  show('var', () => [sloppy(1), sloppy(2)]);
  const same = n => { eval(text('function h() { return n; }')); return h; };
  show('function', () => { const [a, b] = [same(1), same(2)]; return [a(), b(), a === b]; });
  const withs = o => { with (o) return eval(text('x')); };
  show('with', () => [withs({ x: 1 }), withs({ x: 2 })]);
`)(text, show);
