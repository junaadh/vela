// Node's `--disable-proto`.
const fs = require('fs');
const path = require('path');
const os = require('os');
const { execFileSync } = require('child_process');

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'parity-'));
process.on('exit', () => fs.rmSync(root, { recursive: true, force: true }));
const put = (name, text) => {
  fs.mkdirSync(path.dirname(path.join(root, name)), { recursive: true });
  fs.writeFileSync(path.join(root, name), text);
};
const show = (text) => console.log(String(text).replaceAll(fs.realpathSync(root), '.').replaceAll(root, '.'));
const run = (flags, name) => show(execFileSync(process.execPath, [...flags, path.join(root, name)], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim());

put('proto.js', "try { ({}).__proto__; console.log(typeof ({}).__proto__, Object.hasOwn(Object.prototype, '__proto__')); } catch (e) { console.log(e.name, e.code, e.message); }\ntry { ({}).__proto__ = null; console.log('set'); } catch (e) { console.log(e.code); }\nconsole.log(Object.getPrototypeOf({ __proto__: null }));\n");
run(['--disable-proto=delete'], 'proto.js');
run(['--disable-proto=throw'], 'proto.js');

