// Where symbolic links lead, and the case a name is asked with.
const fs = require('fs'), path = require('path');
const root = fs.realpathSync(fs.mkdtempSync(path.join(require('os').tmpdir(), 'links-')));
const at = (name, text) => { fs.mkdirSync(path.dirname(path.join(root, name)), { recursive: true }); fs.writeFileSync(path.join(root, name), text); };
const link = (to, name) => { fs.mkdirSync(path.dirname(path.join(root, name)), { recursive: true }); fs.symlinkSync(to, path.join(root, name)); };
at('store/pkg/lib/file.js', 'module.exports = __filename');
at('store/pkg/package.json', '{"main":"lib/file.js"}');
at('store/pkg/esm.mjs', 'export default import.meta.url');
link('../store/pkg', 'node_modules/pkg');
link('../node_modules', 'app/linked');
link('file.js', 'store/pkg/lib/again.js');
link(path.join(root, 'store/pkg/lib/again.js'), 'store/pkg/lib/absolute.js');
link('./loop-b.js', 'loop-a.js'); link('./loop-a.js', 'loop-b.js'); link('./nowhere.js', 'dangling.js');
at('app/main.js', 'module.exports = require; module.exports.load = (name) => import(name);');
const from = require(path.join(root, 'app/main.js'));
const shown = (text) => String(text).replaceAll(root, '').split('\n')[0];
for (const name of ['pkg', './linked/pkg', './linked/pkg/lib/again', '../store/pkg/lib/absolute.js', '../loop-a.js', '../dangling.js']) {
  try { console.log(name, shown(from(name)), shown(from.resolve(name))); } catch (e) { console.log(name, e.code, shown(e.message)); }
}
(async () => {
  for (const name of ['pkg/esm.mjs', './linked/pkg/esm.mjs', '../loop-a.js', '../dangling.js']) {
    try { console.log(name, shown((await from.load(name)).default)); } catch (e) { console.log(name, e.code, shown(e.message)); }
  }
  // On a file system that ignores case these are two modules.
  at('case.js', 'module.exports = {}');
  let other;
  try { other = from('../CASE.js'); } catch {}
  if (other === undefined) console.log(false, 'CASE.js', 2);
  else console.log(other === from('../case.js'), path.basename(from.resolve('../CASE.js')), Object.keys(require.cache).filter((name) => /case.js$/i.test(name)).length);
  fs.rmSync(root, { recursive: true });
})();
