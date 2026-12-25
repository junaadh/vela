// The two options of family autoselection, against Node.
const net = require('net');
const { spawnSync } = require('child_process');
if (process.argv[2]) {
  console.log(net.getDefaultAutoSelectFamily(), net.getDefaultAutoSelectFamilyAttemptTimeout());
} else {
  for (const flags of [[], ['--no-network-family-autoselection'], ['--network-family-autoselection-attempt-timeout=123']]) {
    process.stdout.write(spawnSync(process.execPath, [...flags, __filename, 'child'], { encoding: 'utf8' }).stdout);
  }
}
