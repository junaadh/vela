'use strict';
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

made('group hostname', 'https://{sub.}?example.com/foo');
made('optional host group', { hostname: '{sub.}?example.com' });
made('escaped colon path', { pathname: '/foo\\:bar' });
made('escaped star', { pathname: '/foo\\*' });
made('escaped question', 'https://example.com/:name\\?foo');
made('bare question modifier', 'https://example.com/:name?foo');
made('custom regexp', { pathname: '/foo/(\\d+)' });
made('named custom', { pathname: '/:id([a-z]+)' });
made('dotstar becomes star', { pathname: '/foo/(.*)' });
made('full wildcard', { pathname: '/foo/*' });
made('star modifier', { pathname: '/foo/**' });
made('plus wildcard', { pathname: '/:seg+' });
made('data escaped', 'data\\:text/plain,hello');
made('data bare', 'data:text/plain,hello');
made('data only', 'data:');
made('about escaped', 'about\\:blank');
made('non special host', 'foo://bar/baz');
made('protocol default http', { protocol: 'http', port: '80' });
made('protocol default https', 'https://example.com:443/');
made('port without protocol', { port: '80' });
made('file empty host', 'file:///tmp/:name');
made('ipv6 brackets', { hostname: '[::1]' });
made('ipv6 pattern', 'http://[\\:\\:1]/');
made('ipv6 port', 'http://[\\:\\:1]:8080/');
made('ipv6 group', { hostname: '[\\:\\:ab\\::num]' });
made('encode pathname', { pathname: '/a b/c?d' });
made('encode search', { search: 'a b&c=d' });
made('encode hash', { hash: 'a b' });
made('encode user', { username: 'a b', password: 'c d' });
made('encode host', { hostname: 'ExAmPle.COM' });
made('unicode host', { hostname: 'café.example' });
made('protocol case', { protocol: 'HTTPS' });
made('relative query base', '?bar', 'https://example.com/foo#baz');
made('relative hash base', '#baz', 'https://example.com/foo?bar');
made('hash keeps search', '#x', 'https://example.com/foo?y');
made('three args', '/A', 'https://a.com/', { ignoreCase: true });
made('null base three', 'https://a.com/', null, {});
made('undefined base three', 'https://a.com/', undefined, {});
made('bad third', 'https://a.com/', 'https://a.com/', 1);
made('number member', { pathname: 1 });
made('ignoreCase string', { pathname: '/a' }, { ignoreCase: 'yes' });

const p = new URLPattern({ pathname: '/foo/:id?' });
say('optional hit', () => p.exec({ pathname: '/foo/9' }));
say('optional miss group', () => p.exec({ pathname: '/foo' }));
say('wildcard empty', () => new URLPattern({ pathname: '/foo/*' }).exec({ pathname: '/foo/' }));
say('wildcard rest', () => new URLPattern({ pathname: '/foo/*' }).exec({ pathname: '/foo/a/b' }));
say('repeat group', () => new URLPattern({ pathname: '/foo{/bar}+' }).exec({ pathname: '/foo/bar/bar' }));
say('hostname star', () => new URLPattern({ hostname: '*.example.com' }).exec({ hostname: 'a.example.com' }));
say('ignore host', () => new URLPattern({ hostname: 'example.com' }, { ignoreCase: true }).test({ hostname: 'EXAMPLE.COM' }));
say('data match', () => new URLPattern('data\\:text/plain,:x').exec('data:text/plain,hi'));
say('ipv6 match', () => new URLPattern('http://[\\:\\:1]/').test('http://[::1]/'));
say('encode match', () => new URLPattern({ pathname: '/a b' }).exec({ pathname: '/a b' }));
say('inputs order', () => Object.keys(new URLPattern({ pathname: '/x' }).exec({
  protocol: 'https',
  pathname: '/x',
  username: undefined,
}).inputs[0]));
say('exec object base', () => new URLPattern().exec({}, 'https://a.com'));
say('test bad base type', () => new URLPattern().test('https://a.com', 1));
say('default port match', () => new URLPattern({ protocol: 'http', port: '80' }).test({ protocol: 'http', port: '80' }));
say('port star match', () => new URLPattern({ port: '80' }).test({ protocol: 'http', port: '80' }));
console.log(lines.join('\n'));
