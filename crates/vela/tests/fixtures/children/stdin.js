// Each child reads its stdin another way; one stops reading, and must end all the same.
const { spawn } = require('node:child_process');

const programs = {
  data: "let n = 0; process.stdin.on('data', (c) => (n += c.length)); process.stdin.on('end', () => console.log(n))",
  iterate: "(async () => { let n = 0; for await (const c of process.stdin) n += c.length; console.log(n); })()",
  paused: "process.stdin.on('data', () => {}); process.stdin.pause(); console.log('left')",
};

(async () => {
  for (const name of Object.keys(programs)) {
    const child = spawn(process.execPath, ['-e', programs[name]], { stdio: ['pipe', 'pipe', 'inherit'] });
    child.stdin.on('error', () => {});
    // The paused one's input is never closed.
    if (name !== 'paused') child.stdin.end(Buffer.alloc(200000, '.'));
    let out = '';
    child.stdout.on('data', (c) => (out += c));
    await new Promise((done) => child.on('close', done));
    console.log(name, out.trim());
  }
})();
