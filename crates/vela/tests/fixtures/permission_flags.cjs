// What the flags of the permission model grant, and what a child process and a worker get of them.
'use strict';
const { spawnSync } = require('child_process');
const fs = require('fs');
const os = require('os');
const path = require('path');

const top = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'vela-permission-')));
process.on('exit', () => fs.rmSync(top, { recursive: true }));
const at = (...names) => path.join(top, ...names);
fs.mkdirSync(at('dir/sub'), { recursive: true });
fs.mkdirSync(at('other'));
for (const name of ['file', 'file2', 'dir/a', 'dir/sub/b', 'other/secret']) fs.writeFileSync(at(name), `text of ${name}`);
fs.writeFileSync(at('dir/dep.cjs'), 'module.exports = "dep";');
fs.writeFileSync(at('other/dep.cjs'), 'module.exports = "not granted";');
fs.writeFileSync(at('other/dep.mjs'), 'export default "not granted";');
fs.writeFileSync(at('dir/package.json'), '{}');
fs.symlinkSync(at('other/secret'), at('dir/link'));
fs.symlinkSync(at('other/dep.cjs'), at('dir/link.cjs'));

const env = { ...process.env };
delete env.NODE_OPTIONS;
const start = (args, more = {}) => spawnSync(process.execPath, args, { cwd: top, env, encoding: 'utf8', ...more });
const clean = (text) => text.replaceAll(top, 'TOP').trimEnd();
const show = (what, args, more) => {
  const { status, stdout, stderr } = start(['--no-warnings', ...args], more);
  const code = stderr && (/ERR_\w+/.exec(stderr)?.[0] ?? 'stderr');
  console.log(`${what}: ${clean(stdout)}${status === 0 && !code ? '' : ` (${status} ${code})`}`);
};

// Paths.
const names = ['.', 'file', 'file2', 'dir', 'dir/', 'dir/a', 'dir/sub/b', 'dir/../file', 'dir/../dir/a', 'other/secret', 'direct', 'nope'];
const has = `${JSON.stringify(names)}.filter((name) => process.permission.has('fs.read', name)).join(' ')`;
for (const paths of [
  ['*'], ['file'], ['dir'], ['dir/'], ['dir/*'], ['dir*'], ['fil*'], ['./dir/../file'], [at('dir/sub')], ['nope'], ['nope/*'], ['.'], ['dir', 'file2'],
  ['file', 'file2'], ['dir/a', 'dir/sub'], ['other/../dir/sub/*', 'other/secret'],
]) show(`read ${clean(paths.join(' '))}`, ['--permission', ...paths.map((given) => `--allow-fs-read=${given}`), '-p', has]);
show('nothing', ['--permission', '-p', has]);
show('scopes', ['--permission', '--allow-fs-read=*', '--allow-worker', '--allow-net', '-p', `
  ['fs', 'fs.read', 'fs.write', 'child', 'worker', 'net', 'addon', 'wasi', 'inspector', 'nope'].map((name) => name + ' ' + process.permission.has(name)).join()`]);
show('all files', ['--permission', '--allow-fs-read=*', '--allow-fs-write=*', '-p', 'process.permission.has("fs")']);
show('drop', ['--permission', '--allow-fs-read=dir', '--allow-fs-read=file', '--allow-child-process', '-p', `
  const { has, drop } = process.permission;
  const all = () => [has('fs.read', 'dir/a'), has('fs.read', 'file'), has('child')].join(' ');
  const told = [all()];
  for (const gone of [['fs.read', 'dir/a'], ['fs.read', 'file'], ['child'], ['fs.read']]) told.push((drop(...gone), all()));
  told.join(', ')`]);
show('no model', ['-p', 'process.permission']);

// Files.
const read = "try { fs.readFileSync(name, 'utf8') } catch (error) { [error.code, error.resource].join(' ') }";
for (const name of ['dir/a', 'dir/link', 'other/secret', 'dir/../other/secret']) {
  show(`readFile ${name}`, ['--permission', '--allow-fs-read=dir', '-p', `var name = ${JSON.stringify(name)}; ${read}`]);
}
show('writeFile', ['--permission', '--allow-fs-write=dir', '-p', `
  [fs.writeFileSync('dir/new', ''), 'other/new'].map((name) => { try { name && fs.writeFileSync(name, ''); return 'written'; } catch (error) { return error.permission; } }).join()`]);
show('copyFile', ['--permission', '--allow-fs-read=dir', '--allow-fs-write=dir', '-p', `
  fs.copyFileSync('dir/a', 'dir/copy'); try { fs.copyFileSync('dir/a', 'other/copy') } catch (error) { error.permission }`]);

// Programs: the entry may be read, and what it loads is asked for.
fs.writeFileSync(at('entry.cjs'), `
  const load = (name) => { try { return require(name); } catch (error) { return error.code; } };
  console.log(load('./dir/dep.cjs'), load('./other/dep.cjs'), load('./dir/link.cjs'));
  import('./other/dep.mjs').catch((error) => console.log('import', error.code));`);
show('entry', ['--permission', 'entry.cjs']);
show('entry and dir', ['--permission', '--allow-fs-read=dir', 'entry.cjs']);
show('entry and all', ['--permission', '--allow-fs-read=*', 'entry.cjs']);
show('entry not granted', ['--permission', at('dir/link.cjs')]);

// Audit.
show('audit', ['--permission-audit', '-p', `
  const told = [];
  require('diagnostics_channel').subscribe('node:permission-model:fs', ({ permission, resource }) => told.push(permission + ' ' + resource));
  fs.readFileSync('file', 'utf8') + fs.existsSync('file2') + ' ' + told.join()`]);

// Children and workers.
const nested = "var show = `[process.permission !== undefined, process.permission?.has('fs.read', '/'), process.permission?.has('fs.write'), process.env.NODE_OPTIONS].join(' ')`; ";
const flags = ['--permission', '--allow-fs-read=*', '--allow-child-process', '--allow-worker'];
show('child', [...flags, '-p', `${nested} child_process.execFileSync(process.execPath, ['-p', show], { encoding: 'utf8' })`]);
show('child with an environment', [...flags, '-p', `${nested} child_process.execFileSync(process.execPath, ['-p', show], { env: {}, encoding: 'utf8' })`]);
show('child with options', [...flags, '-p', `${nested}
  child_process.execFileSync(process.execPath, ['-p', show], { env: { NODE_OPTIONS: '--no-warnings' }, encoding: 'utf8' })`]);
show('child with its own', [...flags, '-p', `${nested}
  child_process.execFileSync(process.execPath, ['--permission', '-p', show], { encoding: 'utf8' })`]);
show('worker', [...flags, '-e', `${nested} new worker_threads.Worker('console.log(' + show + ')', { eval: true })`]);
show('worker with options', [...flags, '-e', `${nested}
  new worker_threads.Worker('console.log(' + show + ')', { eval: true, execArgv: ['--permission', '--allow-fs-write=*'] })`]);
show('from NODE_OPTIONS', ['-p', 'process.permission.has("fs.read", "dir/a")'], { env: { ...env, NODE_OPTIONS: '--permission --allow-fs-read=dir' } });

// What is said of the flags.
show('no --permission', ['--allow-fs-read=*', '-p', '1']);
show('no path', ['--permission', '--allow-fs-read']);
for (const flag of ['--allow-addons', '--allow-child-process', '--allow-inspector', '--allow-wasi', '--allow-worker', '--allow-net', '--allow-fs-read=a,b']) {
  const { stderr } = start(['--permission', flag, '-p', '1']);
  console.log(stderr.split('\n').filter((line) => line.includes(flag.split('=')[0])).map((line) => line.replace(/^\(\w+:\d+\) /, '')).join());
}
