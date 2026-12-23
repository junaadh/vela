// RegExp's legacy static properties. Synchronous; compare with regexp_legacy.node.txt (Node v26.12.1).

for (const k of Object.getOwnPropertyNames(RegExp)) { const d = Object.getOwnPropertyDescriptor(RegExp, k); console.log(k, d.get ? 'get:' + JSON.stringify(d.get.name) + '/' + d.get.length : 'value', d.set ? 'set:' + JSON.stringify(d.set.name) + '/' + d.set.length : '', d.enumerable, d.configurable); }
console.log(Reflect.ownKeys(RegExp).map(String));
const show = () => [RegExp.input, RegExp.$_, RegExp.lastMatch, RegExp['$&'], RegExp.lastParen, RegExp['$+'], RegExp.leftContext, RegExp['$\x60'], RegExp.rightContext, RegExp["$'"], RegExp.$1, RegExp.$9];
console.log('initial', JSON.stringify(show()));
/(b)(c)?/.exec('abd'); console.log('unmatched last group', JSON.stringify(show()));
/x/.exec('abd'); console.log('failed keeps', JSON.stringify(show()));
/(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(k)/.exec('__abcdefghijk__'); console.log('11 groups', JSON.stringify(show()));
'hello'.replace(/l/g, 'L'); console.log('replace g', JSON.stringify(show()));
'a1b2'.replace(/\d/g, () => RegExp.lastMatch); console.log('replace fn', JSON.stringify(show()));
'a,b,c'.split(/,/); console.log('split', JSON.stringify(show()));
'xyz'.search(/y/); console.log('search', JSON.stringify(show()));
'aaa'.match(/a/g); console.log('match g', JSON.stringify(show()));
'aXa'.replace('X', 'y'); console.log('string replace keeps', JSON.stringify(show()));
/q/.test('pqr'); console.log('test', JSON.stringify(show()));
RegExp.input = 'set'; console.log('input set', JSON.stringify(show()));
RegExp.$_ = 5; console.log('$_ set', JSON.stringify(show()), typeof RegExp.input);
for (const k of ['lastMatch','$1','input','leftContext']) { RegExp[k] = 'zz'; console.log('assign', k, RegExp[k]); }
const g = Object.getOwnPropertyDescriptor(RegExp, 'lastMatch').get;
try { g.call({}); } catch (e) { console.log(e.constructor.name, e.message); }
class R extends RegExp {}
try { console.log(R.lastMatch); } catch (e) { console.log(e.constructor.name, e.message); }
new R('p').exec('apb'); console.log('subclass exec', RegExp.lastMatch, RegExp.input);
try { Object.getOwnPropertyDescriptor(RegExp, 'input').set.call({}, 'x'); } catch (e) { console.log(e.constructor.name, e.message); }
RegExp.input = { toString() { console.log('toString called'); return 'obj'; } }; console.log(typeof RegExp.input);
try { RegExp.input = Symbol('s'); } catch (e) { console.log(e.constructor.name, e.message); }
/(?<n>z)/.exec('az'); console.log('named', RegExp.lastParen, RegExp.$1);
/(y)*/.exec(''); console.log('empty', JSON.stringify(show()));
/(\u{1F600})x/u.exec('a\u{1F600}xb'); console.log('astral', JSON.stringify(show()));
const s = /a/y; s.exec('ba'); console.log('sticky fail', RegExp.lastMatch.length);
'abc'.matchAll(/b/g).next(); console.log('matchAll', JSON.stringify(show()));

const keys = () => JSON.stringify([RegExp.input, RegExp.lastMatch, RegExp.lastParen, RegExp.leftContext, RegExp.rightContext, RegExp.$1, RegExp.$2]);
const own = /(b)/; own.exec = function (t) { return RegExp.prototype.exec.call(this, t); };
'abc'.replace(own, 'x'); console.log('own exec replace', keys());
'a1b2'.split(/(\d)/); console.log('split captures', keys());
const re = /,/; re.constructor = { [Symbol.species]: function (r, f) { return new RegExp(r, f); } };
'x,y'.split(re); console.log('species split', keys());
'ab'.split(/$/); console.log('split end only', keys());
'ab'.split(re); console.log('split no match', keys());
/(?<y>\d+)-(\d+)/.exec('on 2026-12 x'); console.log('named and numbered', keys());
'aaa'.replaceAll(/a/g, (m) => RegExp.leftContext + m); console.log('replaceAll fn', keys());
/(1)(2)(3)(4)(5)(6)(7)(8)(9)(0)?/.exec('123456789'); console.log('last beyond nine unmatched', keys(), JSON.stringify(RegExp.$9));
