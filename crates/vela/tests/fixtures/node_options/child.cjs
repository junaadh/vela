const { spawnSync, fork } = require('child_process');
if (process.argv[2] === 'forked') console.log('forked', process.execArgv.length);
else {
  process.stdout.write(spawnSync(process.execPath, ['-e', 'console.log("spawned")'], { encoding: 'utf8' }).stdout);
  fork(__filename, ['forked']);
}
