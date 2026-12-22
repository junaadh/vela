// instanceof with classes, bound functions, methods, getters and proxies.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const show = (n, f) => { try { console.log(n, JSON.stringify(f())); } catch (e) { console.log(n, e.name, e.message); } };
const A = class {}, B = class extends A {}; show('io', () => [new B() instanceof A, {} instanceof A, 5 instanceof A, new A() instanceof B, [] instanceof Object, A.bind() instanceof Function, new A() instanceof A.bind()]); show('io bad', () => ({}) instanceof 5); show('io obj', () => ({}) instanceof {}); show('io has', () => 4 instanceof { [Symbol.hasInstance]: (x) => x > 3 }); show('io get', () => 4 instanceof { get [Symbol.hasInstance]() { return (x) => x > 5; } }); show('io proxy', () => new B() instanceof new Proxy(A, {}));
}
module.exports = lines.join('\n').trimEnd();
