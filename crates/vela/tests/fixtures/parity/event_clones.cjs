// Which events and targets structuredClone takes.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const t = (n, f) => { try { const r = f(); console.log(n, Object.prototype.toString.call(r), r.constructor.name, JSON.stringify(Object.keys(r))); } catch (e) { console.log(n, e.name, e.message); } }; for (const [n, mk] of Object.entries({ Event: () => new Event('x'), Custom: () => new CustomEvent('x', { detail: 1 }), Close: () => new CloseEvent('x'), Err: () => new ErrorEvent('x'), Msg: () => new MessageEvent('x', { data: 1 }), sub: () => new (class A extends Event {})('x'), target: () => new EventTarget(), ac: () => new AbortController(), sig: () => new AbortController().signal, own: () => Object.assign(new Event('x'), { a: 1 }) })) t(n, () => structuredClone(mk()));
}
module.exports = lines.join('\n').trimEnd();
