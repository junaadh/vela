// Nothing `import()` does looks for a `then` that the program gave every object.
const seen = [];
Object.defineProperty(Object.prototype, 'then', { configurable: true, get() { seen.push(new Error().stack.split('\n')[2]); } });
const { default: value } = await import('data:text/javascript,export default 1');
const { q } = (await import('./j.json', { with: { type: 'json' } })).default;
delete Object.prototype.then;
console.log(value, q, seen.length);
