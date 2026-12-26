// The loader works after a program has replaced the globals it uses.
const fs = require('fs');
const path = require('path');
const dir = fs.mkdtempSync(path.join(require('os').tmpdir(), 'replaced-object-'));
const { rmSync } = fs;
const log = console.log;
process.on('warning', (warning) => log(warning.message));
process.on('exit', () => rmSync(dir, { recursive: true }));
fs.writeFileSync(path.join(dir, 'a.js'), "exports.early = 1; exports.seen = require('./b.js'); exports.late = 2;");
fs.writeFileSync(path.join(dir, 'b.js'), "const a = require('./a.js'); module.exports = [a.early, a.late];");
fs.writeFileSync(path.join(dir, 'c.js'), "exports.c = 3;");
function fake() { throw new Error('the replaced one was called'); }
globalThis.Object = fake;
Array.isArray = JSON.parse = fake;
const a = require(path.join(dir, 'a.js'));
log(a.early, a.seen[0], a.seen[1], a.late, a.nothing);
fs.writeFileSync(path.join(dir, "d.json"), '{"d":4}');
log(require(path.join(dir, "d.json")).d);
log(require(path.join(dir, 'c.js')).c);
