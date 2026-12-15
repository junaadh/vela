// Ported from Node.js v26.12.1, lib/child_process.js (MIT: see crates/vela-node/LICENSE).
// The public module is the re-export. `ChildProcess` and the spawn binding live in
// `internal/child_process`.

export {
  ChildProcess,
  exec,
  execFile,
  execFileSync,
  execSync,
  fork,
  spawn,
  spawnSync,
} from 'node:internal/child_process';
import childProcess from 'node:internal/child_process';

export default childProcess;
export { childProcess as 'module.exports' };
