// Ported from Node.js v26.12.1, src/pipe_wrap.cc (MIT: see crates/vela-node/LICENSE).
// `internalBinding('pipe_wrap')`.

import { symbols } from 'node:internal/async_hooks';
import { ConnectWrap, kIpcPipe, kPipe, LibuvStreamWrap } from 'vela:node/stream_wrap';
import { TCP, constants as tcpConstants } from 'vela:node/tcp_wrap';
import { bindPath, connectPath, listen, setMode } from 'vela:node/net';

const { owner_symbol } = symbols;

const constants = {
  SOCKET: 0,
  SERVER: 1,
  IPC: 2,
  UV_READABLE: 1,
  UV_WRITABLE: 2,
};

class PipeConnectWrap extends ConnectWrap {}

class Pipe extends LibuvStreamWrap {
  declare reading: boolean;
  declare [owner_symbol]: object | null;

  constructor(type: number) {
    super(type === constants.SERVER ? 'PIPESERVERWRAP' : 'PIPEWRAP', type === constants.IPC ? kIpcPipe : kPipe);
  }

  protected received(type: number, id: number): TCP | Pipe | undefined {
    switch (type) {
      case 0:
        return LibuvStreamWrap.over(id, () => new TCP(tcpConstants.SOCKET));
      case 4:
        return LibuvStreamWrap.over(id, () => new Pipe(constants.SOCKET));
      default:
        return undefined;
    }
  }

  accept(): Pipe {
    return new Pipe(constants.SOCKET);
  }

  bind(path: string): number {
    return bindPath(LibuvStreamWrap.idOf(this), path);
  }

  listen(backlog: number): number {
    return listen(LibuvStreamWrap.idOf(this), backlog);
  }

  connect(req: PipeConnectWrap, path: string): number {
    return LibuvStreamWrap.connecting(this, req, 'PIPECONNECTWRAP', connectPath(LibuvStreamWrap.idOf(this), path));
  }

  fchmod(mode: number): number {
    return setMode(LibuvStreamWrap.idOf(this), mode);
  }
}

const pipeWrap = { Pipe, PipeConnectWrap, constants };

export { Pipe, PipeConnectWrap, constants, pipeWrap as 'module.exports' };
export default pipeWrap;
