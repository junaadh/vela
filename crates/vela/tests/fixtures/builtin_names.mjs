import { aborted, MIMEType, diff } from 'node:util';
import { opendir, ReadStream, WriteStream, Dir } from 'fs';
import * as fs from 'node:fs';
import fsDefault, { readFileSync } from 'node:fs';
import { EventEmitterAsyncResource, once } from 'events';
import { INSPECT_MAX_BYTES } from 'buffer';
import { availableMemory, getBuiltinModule, exitCode } from 'process';
import { O_RDONLY, SIGINT } from 'constants';
import * as util from 'util';
export { MIMEParams as again } from 'util';
const dyn = await import('node:fs');
console.log(typeof aborted, new MIMEType('a/b').essence, typeof diff, typeof opendir, ReadStream.name, typeof WriteStream, Dir.name);
console.log(dyn === fs, fs.default === fsDefault, fs.readFileSync === readFileSync, fs.opendir === opendir, util.aborted === aborted);
console.log(EventEmitterAsyncResource.name, typeof once, INSPECT_MAX_BYTES, typeof availableMemory, getBuiltinModule('fs') === fsDefault, exitCode, O_RDONLY, SIGINT);
for (const name of ['assert', 'buffer', 'cluster', 'events', 'fs', 'net', 'path', 'path/posix', 'path/win32', 'node:test', 'timers', 'url', 'util/types']) {
  const module = await import(name);
  const missing = Object.keys(module.default).filter((key) => !(key in module) && key !== 'default');
  console.log(name, missing.join());
}
