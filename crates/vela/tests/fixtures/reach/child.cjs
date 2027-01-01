const { execFileSync, execSync, spawn, exec } = require('node:child_process');
console.log(String(execFileSync('/bin/echo', ['a'])), String(execSync('echo b')));
const cat = spawn('/bin/cat');
cat.stdout.on('data', (data) => console.log(String(data)));
cat.on('close', (code) => console.log(code));
cat.stdin.end('c');
exec('echo d', (error, stdout) => console.log(error ?? stdout));
