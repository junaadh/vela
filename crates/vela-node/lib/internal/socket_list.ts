// Ported from Node.js v26.12.1, lib/internal/socket_list.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

import EventEmitter, { type EventEmitter as EventEmitterInstance } from 'node:events';
import { codes } from 'node:internal/errors';

const { ERR_CHILD_CLOSED_BEFORE_REPLY } = codes;

/** What the two ends of a channel tell each other of the sockets that were sent. */
interface SocketListMessage {
  cmd: string;
  key: string;
  count?: number;
}

/** The end of a channel that sockets went through: `process` or a `ChildProcess`. */
interface SocketListChild extends EventEmitterInstance {
  connected: boolean;
  _send(message: SocketListMessage, handle?: undefined, swallowErrors?: boolean): unknown;
}

// This object keeps track of the sockets that are sent
class SocketListSend extends EventEmitter {
  key: string;
  child: SocketListChild;

  constructor(child: SocketListChild, key: string) {
    super();
    this.key = key;
    this.child = child;
    child.once('exit', () => this.emit('exit', this));
  }

  _request(
    msg: SocketListMessage,
    cmd: string,
    swallowErrors: boolean,
    callback: (err: Error | null, msg?: SocketListMessage) => void,
  ): void {
    const self = this;

    if (!this.child.connected) return onclose();
    this.child._send(msg, undefined, swallowErrors);

    function onclose(): void {
      self.child.removeListener('internalMessage', onreply);
      callback(new ERR_CHILD_CLOSED_BEFORE_REPLY());
    }

    function onreply(msg: SocketListMessage): void {
      if (!(msg.cmd === cmd && msg.key === self.key)) return;
      self.child.removeListener('disconnect', onclose);
      self.child.removeListener('internalMessage', onreply);

      callback(null, msg);
    }

    this.child.once('disconnect', onclose);
    this.child.on('internalMessage', onreply);
  }

  close(callback: (err: Error | null) => void): void {
    this._request({
      cmd: 'NODE_SOCKET_NOTIFY_CLOSE',
      key: this.key,
    }, 'NODE_SOCKET_ALL_CLOSED', true, callback);
  }

  getConnections(callback: (err: Error | null, count: number) => void): void {
    this._request({
      cmd: 'NODE_SOCKET_GET_COUNT',
      key: this.key,
    }, 'NODE_SOCKET_COUNT', false, (err, msg) => {
      if (err) return callback(err, 0);
      callback(null, msg!.count!);
    });
  }
}


// This object keeps track of the sockets that are received
class SocketListReceive extends EventEmitter {
  connections: number;
  key: string;
  child: SocketListChild;

  constructor(child: SocketListChild, key: string) {
    super();

    this.connections = 0;
    this.key = key;
    this.child = child;

    function onempty(self: SocketListReceive): void {
      if (!self.child.connected) return;

      self.child._send({
        cmd: 'NODE_SOCKET_ALL_CLOSED',
        key: self.key,
      }, undefined, true);
    }

    this.child.on('internalMessage', (msg: SocketListMessage) => {
      if (msg.key !== this.key) return;

      if (msg.cmd === 'NODE_SOCKET_NOTIFY_CLOSE') {
        // Already empty
        if (this.connections === 0) return onempty(this);

        // Wait for sockets to get closed
        this.once('empty', onempty);
      } else if (msg.cmd === 'NODE_SOCKET_GET_COUNT') {
        if (!this.child.connected) return;
        this.child._send({
          cmd: 'NODE_SOCKET_COUNT',
          key: this.key,
          count: this.connections,
        });
      }
    });
  }

  add(obj: { socket: EventEmitterInstance }): void {
    this.connections++;

    // Notify the previous owner of the socket about its state change
    obj.socket.once('close', () => {
      this.connections--;

      if (this.connections === 0) this.emit('empty', this);
    });
  }
}

export { SocketListSend, SocketListReceive };
