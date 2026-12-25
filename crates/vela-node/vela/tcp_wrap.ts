// Ported from Node.js v26.12.1, src/tcp_wrap.cc (MIT: see crates/vela-node/LICENSE).
// `internalBinding('tcp_wrap')`.

import { symbols } from 'node:internal/async_hooks';
import { ConnectWrap, LibuvStreamWrap, kTcp, type SocketName } from 'vela:node/stream_wrap';
import {
  bind,
  connect,
  listen,
  peername,
  setKeepAlive,
  setNoDelay,
  setTypeOfService,
  sockname,
  typeOfService,
} from 'vela:node/net';
import { refusal, type Refusal } from 'vela:node/refusal';

const { owner_symbol } = symbols;

const constants = {
  SOCKET: 0,
  SERVER: 1,
  UV_TCP_IPV6ONLY: 1,
  UV_TCP_REUSEPORT: 2,
};

class TCPConnectWrap extends ConnectWrap {}

function fill(out: SocketName, found: [number, string, string, number]): number {
  if (found[0] === 0) {
    out.address = found[1];
    out.family = found[2];
    out.port = found[3];
  }
  return found[0];
}

class TCP extends LibuvStreamWrap {
  reading = false;
  [owner_symbol]: object | null = null;
  onconnection: ((this: LibuvStreamWrap, status: number, client?: LibuvStreamWrap) => void) | null = null;

  constructor(type: number) {
    super(type === constants.SERVER ? 'TCPSERVERWRAP' : 'TCPWRAP', kTcp);
  }

  accept(): TCP {
    return new TCP(constants.SOCKET);
  }

  bind(address: string, port: number, flags?: number): number {
    return bind(LibuvStreamWrap.idOf(this), address, port | 0, flags ?? 0);
  }

  bind6(address: string, port: number, flags?: number): number {
    return bind(LibuvStreamWrap.idOf(this), address, port | 0, flags ?? 0);
  }

  listen(backlog: number): number {
    return listen(LibuvStreamWrap.idOf(this), backlog);
  }

  connect(req: TCPConnectWrap, address: string, port: number): number | Refusal {
    let begun: number;
    try {
      begun = connect(LibuvStreamWrap.idOf(this), address, port);
    } catch (error) {
      return refusal(error);
    }
    return LibuvStreamWrap.connecting(this, req, 'TCPCONNECTWRAP', begun);
  }

  connect6(req: TCPConnectWrap, address: string, port: number): number | Refusal {
    return this.connect(req, address, port);
  }

  getsockname(out: SocketName): number {
    return fill(out, sockname(LibuvStreamWrap.idOf(this)));
  }

  getpeername(out: SocketName): number {
    return fill(out, peername(LibuvStreamWrap.idOf(this)));
  }

  setNoDelay(enable: boolean): number {
    return setNoDelay(LibuvStreamWrap.idOf(this), enable);
  }

  /** The delays are in seconds. */
  setKeepAlive(enable: boolean, initialDelay?: number, interval?: number, count?: number): number {
    return setKeepAlive(LibuvStreamWrap.idOf(this), enable, initialDelay ?? 0, interval ?? 1, count ?? 10);
  }

  setTypeOfService(value: number): number {
    return setTypeOfService(LibuvStreamWrap.idOf(this), value);
  }

  getTypeOfService(): number {
    return typeOfService(LibuvStreamWrap.idOf(this));
  }

  /** Closes the connection so that the other end hears it broke. */
  reset(callback?: () => void): number {
    return this.endStream(callback, true);
  }
}

const tcpWrap = { TCP, TCPConnectWrap, constants };

export { TCP, TCPConnectWrap, constants, tcpWrap as 'module.exports' };
export default tcpWrap;
