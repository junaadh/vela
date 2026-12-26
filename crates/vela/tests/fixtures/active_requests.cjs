// The requests of files that `process.getActiveResourcesInfo` and `_getActiveRequests` list.
const fs = require('fs');

const listed = () => process.getActiveResourcesInfo().filter((name) => name.startsWith('FSReq'));
const show = (when) => console.log(when, listed().join(' '), process._getActiveRequests().length);
show('start');
for (let i = 0; i < 3; i++) fs.open(__filename, 'r', (error, fd) => fs.closeSync(fd));
const stat = fs.promises.stat(__filename);
console.log(process._getActiveRequests().map((request) => request.constructor.name).join(' '));
show('queued');
stat.then(() => setTimeout(() => show('end'), 50));
