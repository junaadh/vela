const out = [];
const t = (name, f) => { try { const r = f(); out.push(name + ' ' + (typeof r === 'string' ? r : JSON.stringify(r, (k, v) => typeof v === 'bigint' ? v + 'n' : Object.is(v, -0) ? '-0' : typeof v === 'number' && !isFinite(v) ? String(v) : v))); } catch (e) { out.push(name + ' ' + e.constructor.name + (e.code ? ' ' + e.code : '') + ': ' + e.message); } };
const fns = [encodeURI, encodeURIComponent, decodeURI, decodeURIComponent];
const inputs = ['', 'abc', 'a b&c=d#e?f/g:h@i$j,k;l+m', "-_.!~*'()", 'é€中😀', '\u{0}\u{7f}\u{80}\u{7ff}\u{800}\u{ffff}', String.fromCharCode(0xd800), String.fromCharCode(0xdc00), 'a' + String.fromCharCode(0xd800) + 'b', String.fromCharCode(0xd83d, 0xde00), '%', '%4', '%zz', '%41', '%23%24%26%2B%2C%2F%3A%3B%3D%3F%40', '%c3%a9', '%C3', '%C3%41', '%80', '%C0%AF', '%E0%80%AF', '%ED%A0%80', '%F4%90%80%80', '%F5%80%80%80', '%F0%9F%98%80', '%FF', 'x'.repeat(100) + ' ' + 'é'.repeat(100), ('a long plain stretch ').repeat(20)];
for (const f of fns) {
  inputs.forEach((s, i) => t(f.name + ' ' + i, () => f(s)));
  t(f.name + ' none', () => f());
  t(f.name + ' number', () => f(1.5));
  t(f.name + ' object', () => f({ toString() { return 'a b'; } }));
  t(f.name + ' symbol', () => f(Symbol('s')));
  t(f.name + ' length', () => [f.length, f.name]);
  t(f.name + ' new', () => new f('a'));
}
console.log(out.join('\n'));
