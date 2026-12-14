import EventEmitter from 'node:events';
import { url, open, close, waitForDebugger, Network } from 'node:inspector';

export { url, open, close, waitForDebugger, Network };

export class Session extends EventEmitter {
  connect(): void {}
  connectToMainThread(): void {}
  disconnect(): void {}
  async post(_method: string, _params?: unknown): Promise<Record<string, unknown>> {
    return {};
  }
}

const inspectorPromises = {
  url,
  open,
  close,
  waitForDebugger,
  Session,
  Network,
  console: globalThis.console,
};

export default inspectorPromises;
export { inspectorPromises as 'module.exports' };
