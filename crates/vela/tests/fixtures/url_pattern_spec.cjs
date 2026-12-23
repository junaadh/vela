'use strict';
const lines = [];
const show = (p) => ['protocol', 'username', 'password', 'hostname', 'port', 'pathname', 'search', 'hash'].map((k) => p[k]).join(' ; ') + ' ; ' + p.hasRegExpGroups;
const say = (label, fn) => {
  try { lines.push(label + ' ' + fn()); } catch (e) { lines.push(label + ' !' + e.name + ' ' + e.code + ' ' + e.message); }
};
const made = [
  'https://user:pass@example.com:8080/p/a?q=1#h', 'https://{:sub.}?example.com/x', 'http{s}?://*.example.com/*',
  'https://[::1]:80/', 'https://example.com:443/a', 'data\\:text/*', 'about:blank', 'file:///tmp/*', 'custom+x://h/:p',
  'https://example.com/a/{b/}*c', 'https://example.com/:a.:b', 'https://example.com/(a|b)/(.*)', 'https://example.com/*?*#*',
  'https://example.com/:été', 'https://exämple.com/ü ü?ü#ü', '*://*:*/*', 'https://example.com/a/./b/../c',
  { pathname: '/:x{:y}?' }, { pathname: '{/:x}+' }, { pathname: '/foo{bar}*' }, { pathname: '{:x}a' }, { pathname: ':x(.*)' },
  { pathname: '/(.*)(.*)' }, { pathname: '/:a\\b' }, { pathname: '/{:a}b' }, { pathname: '**' }, { pathname: '/a*?' },
  { pathname: 'b', baseURL: 'https://h.example/x/y?z#w' }, { search: 's', baseURL: 'https://h.example/x/(y)?z#w' },
  { pathname: '/a', baseURL: 'https://u:p@h.example:9/' }, { hostname: '[\\:\\:AB]' }, { port: '8x' }, { port: '65536' },
  { hostname: 'a b' }, { hostname: 'a#b' }, { protocol: 'HTTPS:' }, { protocol: 'a b' }, { pathname: '(' }, { pathname: '/:' },
  { pathname: '/:a/:a' }, { pathname: '/(?<n>x)' }, { pathname: '/(a(b))' }, { pathname: '{a{b}}' }, { pathname: '/a)' },
  { pathname: '/x', search: '?a=1', hash: '#b' }, { protocol: 'data', pathname: 'a b/../c' },
];
for (const input of made) say(JSON.stringify(input), () => show(new URLPattern(input)));
const hit = (pattern, input, base) => {
  const r = base === undefined ? pattern.exec(input) : pattern.exec(input, base);
  return r && ['protocol', 'username', 'password', 'hostname', 'port', 'pathname', 'search', 'hash']
    .map((k) => JSON.stringify(r[k].input) + Object.entries(r[k].groups).map(([n, v]) => n + '=' + v).join(',')).join(' ');
};
say('exec repeat', () => hit(new URLPattern({ pathname: '/:p+/z' }), 'https://h/a/b/c/z'));
say('exec star', () => hit(new URLPattern({ pathname: '/*.:ext?' }), 'https://h/a.b.js'));
say('exec group', () => hit(new URLPattern({ pathname: '/x{/y}?' }), 'https://h/x/y'));
say('exec base', () => hit(new URLPattern('https://h.example/a/:b'), '/a/1', 'https://h.example/'));
say('exec relative', () => hit(new URLPattern({ pathname: '/a/:b' }), { pathname: 'c', baseURL: 'https://h/a/d' }));
say('exec bad', () => hit(new URLPattern(), 'not a url'));
say('exec default port', () => hit(new URLPattern({ protocol: 'https', port: '' }), 'https://h:443/'));
say('case', () => new URLPattern({ pathname: '/ABC' }, { ignoreCase: true }).test('https://h/abc') + ' ' + new URLPattern({ pathname: '/ABC' }).test('https://h/abc'));
console.log(lines.join('\n'));
