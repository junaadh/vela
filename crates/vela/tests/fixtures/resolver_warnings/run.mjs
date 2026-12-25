import { createRequire } from 'node:module';
import './two.mjs';
import 'nomain';
import 'shortmain';
import 'dirmain';
import 'fullmain';
import 'maps/x//y.js';
import 'maps/lead//z.js';
import 'maps/doubled';
const show = (error) => console.log(error.name, error.code, error.message);
await import('maps/pat/t.js').catch(show);
await import('maps/trail/').catch(show);
await import('maps/trail/').catch(show);
await import('self/a//b.js');
await import('#in//b.js');
const require = createRequire(import.meta.url);
for (const name of ['maps/x//y.js', 'maps/doubled', 'maps/trail/', 'self/a//b.js', '#in//b.js', 'self/none', 'nomain', 'shortmain']) {
  try { require(name); } catch (error) { show(error); }
}
const name = 'nomain'; await import(name);
import.meta.resolve('maps/x//y.js');
import.meta.resolve('maps/x//y.js');
process.on('exit', () => console.log('end'));
