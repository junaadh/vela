const fs = require('node:fs');
const path = require('node:path');
const dir = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'vela-watch-'));

function watchDeletion(bigint) {
  const file = path.join(dir, String(bigint));
  fs.writeFileSync(file, 'abc');
  fs.watchFile(file, { interval: 10, bigint }, (curr, prev) => {
    fs.unwatchFile(file);
    console.log(typeof curr.size, String(curr.size), String(prev.size),
                String(curr.mtimeMs), String(curr.birthtimeMs));
    if (bigint) fs.rmdirSync(dir);
    else watchDeletion(true);
  });
  setTimeout(() => fs.unlinkSync(file), 75);
}

watchDeletion(false);
