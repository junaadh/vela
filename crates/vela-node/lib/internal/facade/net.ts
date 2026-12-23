// What an ES module may import from `node:net` by name beyond its own exports: members it
// loads only when asked for (see `builtin_facade` in vela-front). Node's facade reads all.
import builtin from 'node:net';

export * from 'node:net';
export { default } from 'node:net';
export const {
  _createServerHandle,
  BlockList,
  SocketAddress,
} = builtin;
