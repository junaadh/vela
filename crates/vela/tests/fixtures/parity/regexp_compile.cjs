// RegExp.prototype.compile.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const r = /x/g; const t = (n, f) => { try { console.log(n, String(f())); } catch (e) { console.log(n, e.name, e.message); } };
t('has', () => typeof RegExp.prototype.compile + ' ' + RegExp.prototype.compile?.length); t('desc', () => JSON.stringify(Object.getOwnPropertyDescriptor(RegExp.prototype, 'compile')));
t('c', () => { r.lastIndex = 5; const s = r.compile('a+', 'i'); return (s === r) + r.source + r.flags + r.lastIndex + r.test('AA'); }); t('none', () => r.compile()); t('re', () => r.compile(/z/m)); t('reflags', () => r.compile(/z/m, 'g')); t('bad', () => r.compile('(')); t('after', () => r); t('badf', () => r.compile('a', 'qq')); class S extends RegExp {} t('sub', () => new S('a').compile('b')); t('recv', () => RegExp.prototype.compile.call({}, 'a')); t('undef', () => r.compile(undefined, undefined)); t('frozen', () => { try { Object.freeze(/a/).compile('b'); } catch (e) { return e.name; } });
}
module.exports = lines.join('\n').trimEnd();
