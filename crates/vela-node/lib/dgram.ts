// Ported from Node.js v26.12.1, lib/dgram.js (MIT: see crates/vela-node/LICENSE).
// The public module is the re-export. The socket and the UDP binding live in
// `internal/dgram`.

export { Socket, createSocket } from 'node:internal/dgram';
import dgram from 'node:internal/dgram';

export default dgram;
export { dgram as 'module.exports' };
