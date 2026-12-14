// Node's `inspector` module: Vela does not run a V8 inspector protocol server,
// so `url()` returns `undefined` and Session methods fail cleanly when invoked.
import EventEmitter from 'node:events';

export function url(): string | undefined {
  return undefined;
}

export function open(_port?: number, _host?: string, _wait?: boolean): void {}

export function close(): void {}

export function waitForDebugger(): void {}

export class Session extends EventEmitter {
  connect(): void {}
  connectToMainThread(): void {}
  disconnect(): void {}
  post(_method: string, _params?: unknown, callback?: (err: Error | null, res?: unknown) => void): void {
    const cb = typeof _params === 'function' ? (_params as (err: Error | null, res?: unknown) => void) : callback;
    if (cb) {
      queueMicrotask(() => cb(null, {}));
    }
  }
}

export const Network = {
  requestWillBeSent(): void {},
  responseReceived(): void {},
  loadingFinished(): void {},
  loadingFailed(): void {},
  dataReceived(): void {},
};

const inspector = {
  url,
  open,
  close,
  waitForDebugger,
  Session,
  Network,
  console: globalThis.console,
};

export default inspector;
export { inspector as 'module.exports' };
