// `fs.Utf8Stream` with a `writeSync` of the program that gives nothing back: all was written.
const fs = require('fs');
const path = require('path');
const os = require('os');

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'utf8-'));
const file = path.join(root, 'out.log');
let calls = 0;
const stream = new fs.Utf8Stream({
  fd: fs.openSync(file, 'w'),
  sync: true,
  minLength: 0,
  fs: { writeSync: (...args) => { if (calls++ === 0) return 0; fs.writeSync(...args); } },
});
stream.on('ready', () => {
  stream.write('hello world\n');
  stream.write('something else\n');
  stream.end();
  stream.on('finish', () => {
    console.log(JSON.stringify(fs.readFileSync(file, 'utf8')), calls);
    fs.rmSync(root, { recursive: true });
  });
});
