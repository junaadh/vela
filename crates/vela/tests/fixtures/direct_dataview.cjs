const out = [];
const t = (name, f) => { try { const r = f(); out.push(name + ' ' + (typeof r === 'string' ? r : JSON.stringify(r, (k, v) => typeof v === 'bigint' ? v + 'n' : Object.is(v, -0) ? '-0' : typeof v === 'number' && !isFinite(v) ? String(v) : v))); } catch (e) { out.push(name + ' ' + e.constructor.name + (e.code ? ' ' + e.code : '') + ': ' + e.message); } };
const types = ['Int8', 'Uint8', 'Int16', 'Uint16', 'Int32', 'Uint32', 'Float16', 'Float32', 'Float64', 'BigInt64', 'BigUint64'];
for (const n of types) {
  const big = n.startsWith('Big');
  const v = big ? -2n : -2.5;
  t(n + ' roundtrip', () => { const d = new DataView(new ArrayBuffer(16), 1); d['set' + n](1, v); d['set' + n](8, v, true); return [d['get' + n](1), d['get' + n](8, true), d['get' + n](1, true), Array.from(new Uint8Array(d.buffer))]; });
  t(n + ' index', () => { const d = new DataView(new ArrayBuffer(16)); return [d['get' + n](), d['get' + n]('1'), d['get' + n](1.9), d['get' + n](-0), d['get' + n](NaN)]; });
  for (const i of [-1, 16, 1e20, Infinity]) t(n + ' get ' + i, () => new DataView(new ArrayBuffer(16))['get' + n](i));
  t(n + ' set range', () => new DataView(new ArrayBuffer(16))['set' + n](16, big ? 1n : 1));
  t(n + ' wrong value', () => new DataView(new ArrayBuffer(16))['set' + n](0, big ? 1 : 1n));
  t(n + ' receiver', () => DataView.prototype['get' + n].call(new Uint8Array(8), 0));
  t(n + ' order', () => { const log = []; const d = new DataView(new ArrayBuffer(16)); d['set' + n]({ valueOf() { log.push('i'); return 0; } }, { valueOf() { log.push('v'); return big ? 1n : 1; } }); return log; });
  t(n + ' detached', () => { const b = new ArrayBuffer(16); const d = new DataView(b); b.transfer(); return d['get' + n](0); });
  t(n + ' detach in value', () => { const b = new ArrayBuffer(16); const d = new DataView(b); d['set' + n](0, { valueOf() { b.transfer(); return big ? 1n : 1; } }); });
  t(n + ' resized', () => { const b = new ArrayBuffer(16, { maxByteLength: 32 }); const d = new DataView(b, 8, 8); b.resize(4); return d['get' + n](0); });
  t(n + ' tracking', () => { const b = new ArrayBuffer(16, { maxByteLength: 32 }); const d = new DataView(b); b.resize(32); d['set' + n](24, big ? 3n : 3); b.resize(8); return d['get' + n](24); });
}
t('shared', () => { const d = new DataView(new SharedArrayBuffer(8)); d.setInt32(0, 5); return d.getInt32(0); });
console.log(out.join('\n'));
