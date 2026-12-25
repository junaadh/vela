// What --permission refuses with only this file to read: the errors, their order, and the channels.
'use strict';
const fs = require('fs');
const channels = require('diagnostics_channel');
const dgram = require('dgram');
const dns = require('dns');
const net = require('net');
const childProcess = require('child_process');
const { Worker } = require('worker_threads');

const seen = [];
for (const name of ['fs', 'child', 'worker', 'net', 'addon']) {
  channels.subscribe(`node:permission-model:${name}`, (message, channel) => {
    seen.push(`${channel.slice(22)} ${message.permission} ${JSON.stringify(message.resource)} ${message.drop}`);
  });
}
const no = '/vela-not-granted/../vela-not-granted/x';
// In short, as each of these comes a hundred times.
const short = (text) => String(text).replace('Access to this API has been restricted', 'Restricted')
  .replace(' to manage permissions.', '').replaceAll('ERR_ACCESS_DENIED', 'EAD').replaceAll(no, 'NO').replaceAll('permission,resource', 'p,r');
const tell = (what, error) => {
  const told = error ? [error.name, error.code, error.message, error.permission, error.resource, Object.keys(error).join()] : [];
  console.log(short([what, ...told, ...seen.splice(0)].join(' | ')));
};
const sync = (what, run) => {
  try {
    tell(`${what} gave ${run()}`);
  } catch (error) {
    tell(what, error);
  }
};

const calls = {
  access: [no], appendFile: [no, ''], chmod: [no, 0o600], chown: [no, 1, 1], copyFile: [no, no + 'y'], cp: [no, no + 'y'],
  lchown: [no, 1, 1], link: [no, no + 'y'], lstat: [no], lutimes: [no, 1, 1], mkdir: [no], mkdtemp: [no], open: [no], opendir: [no],
  readFile: [no], readdir: [no], readlink: [no], realpath: [no], rename: [no, no + 'y'], rm: [no], rmdir: [no], stat: [no],
  statfs: [no], symlink: [no, no + 'y'], truncate: [no], unlink: [no], utimes: [no, 1, 1], writeFile: [no, ''],
  fchmod: [1, 0o600], fchown: [1, 1, 1], fdatasync: [1], fsync: [1], futimes: [1, 1, 1],
};
for (const [name, args] of Object.entries(calls)) sync(`${name}Sync`, () => fs[`${name}Sync`](...args));
sync('existsSync', () => fs.existsSync(no));
sync('watch', () => fs.watch(no));
sync('watchFile', () => fs.watchFile(no, () => {}));
sync('chdir', () => process.chdir('/vela-not-granted'));
try {
  require(no);
} catch (error) {
  console.log('require', error.code);
}
seen.length = 0;
sync('binding', () => process.binding('fs'));
sync('dlopen', () => process.dlopen({ exports: {} }, no));
sync('spawn', () => childProcess.spawn('ls', []));
sync('spawnSync', () => childProcess.spawnSync('ls', []).status);
sync('execSync', () => childProcess.execSync('ls'));
sync('Worker', () => new Worker(__filename));
sync('listen', () => net.createServer().listen(0));
sync('listen on a path', () => net.createServer().listen(no));
sync('path is frozen', () => Object.isFrozen(require('path')));
sync('permission', () => JSON.stringify([Object.getOwnPropertyDescriptor(process, 'permission')]));

(async () => {
  // A callback is told before the call returns.
  for (const [name, args] of Object.entries(calls)) {
    await new Promise((resolve) => {
      let returned = false;
      try {
        fs[name](...args, (error) => {
          tell(`${name} ${returned ? 'later' : 'at once'}`, error);
          resolve();
        });
      } catch (error) {
        tell(`${name} threw`, error);
        resolve();
      }
      returned = true;
    });
  }
  for (const [name, args] of Object.entries(calls)) {
    if (fs.promises[name] !== undefined) await fs.promises[name](...args).then(() => tell(name), (error) => tell(`promises.${name}`, error));
  }
  await import('file:///vela-not-granted/x.mjs').catch((error) => console.log('import', error.code));
  seen.length = 0;
  const event = (what, emitter) => new Promise((resolve) => emitter.on('error', (error) => {
    tell(what, error);
    resolve();
  }));
  await event('connect', net.connect(1, '127.0.0.1'));
  await event('connect to a path', net.connect(no));
  const bound = dgram.createSocket('udp4');
  const failed = event('dgram bind', bound);
  bound.bind(0, '127.0.0.1');
  await failed;
  await new Promise((resolve) => dns.lookup('localhost', (error) => {
    tell('lookup', error);
    resolve();
  }));
  await new Promise((resolve) => dns.resolve4('example.com', (error) => {
    tell('resolve4', error);
    resolve();
  }));
  await dns.promises.lookupService('127.0.0.1', 80).catch((error) => tell('lookupService', error));
  await dns.promises.reverse('127.0.0.1').catch((error) => tell('reverse', error));
})();
