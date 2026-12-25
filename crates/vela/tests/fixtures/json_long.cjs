// JSON text of many megabytes, and what cannot be written at once in it.
const { createHash } = require('crypto');
const digest = (text) => text.length + ' ' + createHash('sha256').update(text).digest('hex').slice(0, 16);
const row = (i) => ({ id: i, name: 'field' + i, isList: i % 2 === 0, types: [{ type: 'String', location: 'scalar', of: null }], note: i % 7 ? undefined : 'é\n"' });
const rows = Array.from({ length: 120000 }, (_, i) => row(i));
console.log(digest(JSON.stringify(rows)), digest(JSON.stringify({ rows }, null, 1)), digest(JSON.stringify(rows, ['id', 'types', 'type'])));
console.log(digest(JSON.stringify(['x'.repeat(9e6), 'y', '😀'.repeat(3e6), { z: 1 }])));
let calls = 0;
rows.push({ toJSON: () => 'made ' + ++calls }, { get seen() { return ++calls; } }, new Date(0), new Map(), [, 1], Object.create({ inherited: 1 }));
console.log(digest(JSON.stringify(rows)), calls);
rows.push({ big: 1n });
try { JSON.stringify(rows); } catch (error) { console.log(error.name, error.message); }
rows.pop();
rows.push(rows);
try { JSON.stringify(rows); } catch (error) { console.log(error.name, error.message); }
