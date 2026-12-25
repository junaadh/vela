// The members of `process` that change who it runs as, and those that end or replace it.
const { spawnSync } = require('node:child_process');

const attempt = (name, run) => {
  try {
    console.log(name, run());
  } catch (error) {
    console.log(name, error.name, error.code, error.syscall, error.message.split('\n')[0]);
  }
};
for (const name of ['setuid', 'seteuid', 'setgid', 'setegid']) {
  attempt(`${name} no such`, () => process[name]('no-such-name-here'));
  attempt(`${name} object`, () => process[name]({}));
  attempt(`${name} negative`, () => process[name](-1));
}
attempt('own uid', () => process.setuid(process.getuid()));
attempt('own euid', () => process.seteuid(process.geteuid()));
attempt('own gid', () => process.setgid(process.getgid()));
attempt('own egid', () => process.setegid(process.getegid()));
attempt('setgroups none', () => process.setgroups());
attempt('setgroups number', () => process.setgroups([1, -1]));
attempt('setgroups no such', () => process.setgroups(['no-such-group-here']));
attempt('initgroups none', () => process.initgroups());
attempt('initgroups no such', () => process.initgroups('no-such-name-here', 'no-such-group-here'));
attempt('execve', () => process.execve('/no/such/program', ['x'], {}));
attempt('abort', () => new process.abort());
for (const name of ['test', 'node:test', 'sea', 'fs']) {
  console.log(name, typeof process.getBuiltinModule(name));
}

const child = (source, ...flags) => {
  const { status, stdout } = spawnSync(process.execPath, [...flags, '-e', source], { encoding: 'utf8' });
  console.log(status, stdout.trim());
};
child('process._fatalException = 1; throw new Error("x")');
child('process._fatalException = (e) => { console.log("replaced", e.message); return true; }; throw new Error("x")');
child('process.on("uncaughtException", () => { throw new Error("y"); }); throw new Error("x")');
child('process.on("exit", (code) => console.log("exit", code)); throw new Error("x")');
