'use strict';
const url = require('node:url');
const { inspect } = require('node:util');
const lines = [];
const say = (label, fn) => {
  try {
    const v = fn();
    lines.push(label + ' ' + (typeof v === 'string' ? v : JSON.stringify(v)));
  } catch (e) {
    lines.push(label + ' !' + e.constructor.name + ' ' + e.code + ' ' + e.message);
  }
};
const parts = ['protocol', 'username', 'password', 'hostname', 'port', 'pathname', 'search', 'hash'];
const shape = (p) => parts.map((k) => p[k]).join(' ; ') + ' ; ' + p.hasRegExpGroups;
const made = (label, ...args) => say(label, () => shape(new URLPattern(...args)));
say('same', () => url.URLPattern === URLPattern);
say('typeof', () => typeof URLPattern + ' ' + URLPattern.length + ' ' + URLPattern.name);
say('global', () => inspect(Object.getOwnPropertyDescriptor(globalThis, 'URLPattern'), { breakLength: Infinity }));
say('proto keys', () => Reflect.ownKeys(URLPattern.prototype).map(String));
say('statics', () => Reflect.ownKeys(URLPattern));
for (const k of Reflect.ownKeys(URLPattern.prototype)) {
  const d = Object.getOwnPropertyDescriptor(URLPattern.prototype, k);
  say('descriptor ' + String(k), () => [d.enumerable, d.configurable, d.writable, d.get?.name, d.set?.name,
    typeof d.value === 'function' ? d.value.name + '/' + d.value.length : d.value]);
}
made('no args');
made('empty object', {});
made('object', { pathname: '/users/:id' });
made('object all', { protocol: 'http{s}?', username: 'u', password: 'p', hostname: '*.example.com', port: '80', pathname: '/a/*', search: 'q=:q', hash: 'h' });
made('string', 'https://example.com/books/:id');
made('string query', 'https://*.example.com:8080/a?b=:c#d');
made('relative with base', '/a/:b', 'https://example.com/x/y');
made('relative path base', 'c', 'https://example.com/x/y?z#w');
made('object with baseURL', { pathname: 'b', baseURL: 'https://example.com/a/' });
made('default port', 'https://example.com:443/');
made('ipv6', 'http://[\\:\\:1]/');
made('regexp group', { pathname: '/(\\d+)' });
made('named regexp', { pathname: '/:id(\\d+)?' });
made('modifiers', { pathname: '/:a*/:b+/{c}?' });
made('unicode', { pathname: '/café x' });
made('non special', 'data:foo/*');
made('ignoreCase second', { pathname: '/A' }, { ignoreCase: true });
made('string options', 'https://a.com/', { ignoreCase: true });
made('string base options', '/A', 'https://a.com/', { ignoreCase: true });
made('relative without base', '/a');
made('empty string', '');
made('number', 1);
made('null', null);
made('boolean options', {}, 1);
made('null options', {}, null);
made('object and base', {}, 'https://a.com');
made('bad base', 'a', 'nope');
made('bad pattern', { pathname: '/(' });
made('duplicate name', { pathname: '/:a/:a' });
made('bad hostname', { hostname: 'a b' });
made('bad port', { port: 'abc' });
say('no new', () => URLPattern({}));
say('foreign this', () => URLPattern.prototype.test.call({}, 'https://a.com'));
say('foreign getter', () => Object.getOwnPropertyDescriptor(URLPattern.prototype, 'pathname').get.call({}));
const p = new URLPattern('https://example.com/books/:id(\\d+)');
say('test yes', () => p.test('https://example.com/books/12'));
say('test no', () => p.test('https://example.com/books/x'));
say('test object', () => p.test({ protocol: 'https', hostname: 'example.com', pathname: '/books/1' }));
say('test base', () => p.test('12', 'https://example.com/books/'));
say('test invalid', () => p.test('nope'));
say('test nothing', () => p.test());
say('test number', () => p.test(1));
say('test object and base', () => p.test({}, 'https://a.com'));
say('exec', () => p.exec('https://u:p@example.com/books/12?a#b'));
say('exec no', () => p.exec('https://example.org/'));
say('exec base', () => p.exec('12', 'https://example.com/books/'));
say('exec object', () => new URLPattern({ pathname: '/:a/*' }).exec({ pathname: '/x/y/z' }));
say('exec optional', () => new URLPattern({ pathname: '/a{/:b}?' }).exec({ pathname: '/a' }));
say('exec repeat', () => new URLPattern({ pathname: '/:b+' }).exec({ pathname: '/a/c' }));
say('exec ignore case', () => new URLPattern({ pathname: '/a' }, { ignoreCase: true }).test({ pathname: '/A' }));
say('exec empty', () => new URLPattern().exec());
say('inspect', () => inspect(p));
say('inspect depth', () => inspect({ a: { b: { c: p } } }));
say('inspect compact', () => inspect(new URLPattern(), { breakLength: Infinity }));
say('toString', () => String(p));
say('tag', () => Object.prototype.toString.call(p));
say('json', () => JSON.stringify(p));
say('keys', () => Reflect.ownKeys(p).map(String));
say('subclass', () => { class P extends URLPattern {} return inspect(new P()).split('\n')[0]; });
say('clone', () => structuredClone(p));
const order = [];
say('getter order', () => {
  const init = {};
  for (const k of ['pathname', 'baseURL', 'hash', 'hostname', 'password', 'port', 'protocol', 'search', 'username']) {
    Object.defineProperty(init, k, { get() { order.push(k); return undefined; }, enumerable: true });
  }
  new URLPattern(init, { get ignoreCase() { order.push('ignoreCase'); return false; } });
  return order;
});
console.log(lines.join('\n'));
