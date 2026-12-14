// First-class WebAssembly JS API backed by pure-Rust `wasmi` (`vela:node/wasm`).

import {
  validate as hostValidate,
  compile as hostCompile,
  moduleExports as hostModuleExports,
  moduleImports as hostModuleImports,
  instantiate as hostInstantiate,
  memorySyncToJs as hostMemorySyncToJs,
  memorySyncFromJs as hostMemorySyncFromJs,
  memoryGrow as hostMemoryGrow,
  globalGet as hostGlobalGet,
  globalSet as hostGlobalSet,
  callFunc as hostCallFunc,
} from 'vela:node/wasm';

const {
  ArrayBuffer,
  Error,
  Number,
  ObjectCreate,
  ObjectDefineProperty,
  PromiseReject,
  PromiseResolve,
  RangeError,
  TypeError,
  Uint8Array,
} = primordials;

function toUint8Array(source: unknown): Uint8Array {
  if (source instanceof Uint8Array) {
    return source;
  }
  if (ArrayBuffer.isView(source)) {
    return new Uint8Array(source.buffer, source.byteOffset, source.byteLength);
  }
  if (source instanceof ArrayBuffer) {
    return new Uint8Array(source);
  }
  throw new TypeError('WebAssembly: argument must be a BufferSource');
}

class CompileError extends Error {
  constructor(message?: string) {
    super(message);
    this.name = 'CompileError';
  }
}

class LinkError extends Error {
  constructor(message?: string) {
    super(message);
    this.name = 'LinkError';
  }
}

class RuntimeError extends Error {
  constructor(message?: string) {
    super(message);
    this.name = 'RuntimeError';
  }
}

class WasmMemory {
  #instId: number;
  #name: string;
  #buffer: ArrayBuffer;
  #view: Uint8Array;
  #maximum: number | undefined;

  constructor(
    descriptor: { initial: number; maximum?: number } | { _instId: number; _name: string; _byteLength: number },
  ) {
    if ('_instId' in descriptor) {
      this.#instId = descriptor._instId;
      this.#name = descriptor._name;
      this.#buffer = new ArrayBuffer(descriptor._byteLength);
      this.#view = new Uint8Array(this.#buffer);
      if (descriptor._byteLength > 0) {
        hostMemorySyncToJs(this.#instId, this.#name, this.#view);
      }
    } else {
      this.#instId = 0;
      this.#name = '';
      const initial = Number(descriptor?.initial ?? 0);
      if (initial < 0 || initial > 65536) {
        throw new RangeError('WebAssembly.Memory: initial pages out of range');
      }
      this.#maximum = descriptor?.maximum;
      this.#buffer = new ArrayBuffer(initial * 65536);
      this.#view = new Uint8Array(this.#buffer);
    }
  }

  get buffer(): ArrayBuffer {
    return this.#buffer;
  }

  _view(): Uint8Array {
    return this.#view;
  }

  _resizeFromHost(newByteLen: number): void {
    if (newByteLen === this.#buffer.byteLength) return;
    this.#buffer = new ArrayBuffer(newByteLen);
    this.#view = new Uint8Array(this.#buffer);
    if (newByteLen > 0 && this.#instId !== 0) {
      hostMemorySyncToJs(this.#instId, this.#name, this.#view);
    }
  }

  grow(delta: number): number {
    const pages = Number(delta) >>> 0;
    if (this.#instId !== 0) {
      const [ok, prev, newBytes] = hostMemoryGrow(this.#instId, this.#name, pages, this.#view);
      if (!ok) {
        throw new RangeError('WebAssembly.Memory.grow(): Unable to grow instance memory');
      }
      this.#buffer = new ArrayBuffer(newBytes);
      this.#view = new Uint8Array(this.#buffer);
      if (newBytes > 0) {
        hostMemorySyncToJs(this.#instId, this.#name, this.#view);
      }
      return prev;
    }
    const prevPages = this.#buffer.byteLength / 65536;
    const nextPages = prevPages + pages;
    if (nextPages > 65536 || (this.#maximum !== undefined && nextPages > this.#maximum)) {
      throw new RangeError('WebAssembly.Memory.grow(): Unable to grow memory');
    }
    const nextBuf = new ArrayBuffer(nextPages * 65536);
    const nextView = new Uint8Array(nextBuf);
    nextView.set(this.#view);
    this.#buffer = nextBuf;
    this.#view = nextView;
    return prevPages;
  }
}

class WasmGlobal {
  #instId: number;
  #name: string;
  #mutable: boolean;
  #value: number | bigint;

  constructor(
    descriptor: { value: string; mutable?: boolean } | { _instId: number; _name: string },
    val?: number | bigint,
  ) {
    if ('_instId' in descriptor) {
      this.#instId = descriptor._instId;
      this.#name = descriptor._name;
      this.#mutable = true;
      const [, v] = hostGlobalGet(this.#instId, this.#name);
      this.#value = v;
    } else {
      this.#instId = 0;
      this.#name = '';
      this.#mutable = Boolean(descriptor?.mutable);
      this.#value = val ?? 0;
    }
  }

  get value(): number | bigint {
    if (this.#instId !== 0) {
      const [, v] = hostGlobalGet(this.#instId, this.#name);
      return v;
    }
    return this.#value;
  }

  set value(v: number | bigint) {
    if (this.#instId !== 0) {
      const [ok, err] = hostGlobalSet(this.#instId, this.#name, Number(v));
      if (!ok) throw new TypeError(err);
      return;
    }
    if (!this.#mutable) throw new TypeError('WebAssembly.Global is immutable');
    this.#value = v;
  }

  valueOf(): number | bigint {
    return this.value;
  }
}

class WasmTable {
  #elements: unknown[];

  constructor(descriptor: { element: string; initial: number; maximum?: number }) {
    const initial = Number(descriptor?.initial ?? 0);
    this.#elements = new Array(initial).fill(null);
  }

  get length(): number {
    return this.#elements.length;
  }

  get(index: number): unknown {
    return this.#elements[index];
  }

  set(index: number, value: unknown): void {
    this.#elements[index] = value;
  }

  grow(delta: number, value: unknown = null): number {
    const prev = this.#elements.length;
    for (let i = 0; i < delta; i++) {
      this.#elements.push(value);
    }
    return prev;
  }
}

class WasmModule {
  _id: number;

  constructor(bytes: BufferSource) {
    const u8 = toUint8Array(bytes);
    const [ok, errMsg, id] = hostCompile(u8);
    if (!ok) {
      throw new CompileError(errMsg);
    }
    this._id = id;
  }

  static exports(mod: WasmModule): Array<{ name: string; kind: string }> {
    if (!(mod instanceof WasmModule)) {
      throw new TypeError('Argument 0 must be a WebAssembly.Module');
    }
    const flat = hostModuleExports(mod._id);
    const out: Array<{ name: string; kind: string }> = [];
    for (let i = 0; i < flat.length; i += 2) {
      out.push({ name: flat[i], kind: flat[i + 1] });
    }
    return out;
  }

  static imports(mod: WasmModule): Array<{ module: string; name: string; kind: string }> {
    if (!(mod instanceof WasmModule)) {
      throw new TypeError('Argument 0 must be a WebAssembly.Module');
    }
    const flat = hostModuleImports(mod._id);
    const out: Array<{ module: string; name: string; kind: string }> = [];
    for (let i = 0; i < flat.length; i += 3) {
      out.push({ module: flat[i], name: flat[i + 1], kind: flat[i + 2] });
    }
    return out;
  }

  static customSections(_mod: WasmModule, _sectionName: string): ArrayBuffer[] {
    return [];
  }
}

class WasmInstance {
  exports: Record<string, unknown>;

  constructor(mod: WasmModule, importObject?: Record<string, Record<string, unknown>>) {
    if (!(mod instanceof WasmModule)) {
      throw new TypeError('Argument 0 must be a WebAssembly.Module');
    }
    const [ok, errMsg, instId, expList, primaryMemName, primaryMemBytes] = hostInstantiate(mod._id, importObject);
    if (!ok) {
      throw new LinkError(errMsg);
    }

    let primaryMemory: WasmMemory | null = null;
    if (primaryMemName) {
      primaryMemory = new WasmMemory({
        _instId: instId,
        _name: primaryMemName,
        _byteLength: primaryMemBytes,
      });
    }

    const exportsObj: Record<string, unknown> = ObjectCreate(null);
    for (let i = 0; i < expList.length; i += 2) {
      const name = expList[i];
      const kind = expList[i + 1];
      if (kind === 'memory') {
        exportsObj[name] = name === primaryMemName && primaryMemory
          ? primaryMemory
          : new WasmMemory({ _instId: instId, _name: name, _byteLength: primaryMemBytes });
      } else if (kind === 'global') {
        exportsObj[name] = new WasmGlobal({ _instId: instId, _name: name });
      } else if (kind === 'function') {
        exportsObj[name] = (...rawArgs: unknown[]): unknown => {
          const numArgs: number[] = [];
          for (let j = 0; j < rawArgs.length; j++) {
            numArgs.push(Number(rawArgs[j]));
          }
          const view = primaryMemory ? primaryMemory._view() : undefined;
          const [callOk, callErr, results, newMemBytes] = hostCallFunc(
            instId,
            name,
            numArgs,
            primaryMemName,
            view,
          );
          if (!callOk) {
            throw new RuntimeError(callErr);
          }
          if (primaryMemory && newMemBytes > 0 && newMemBytes !== primaryMemory.buffer.byteLength) {
            primaryMemory._resizeFromHost(newMemBytes);
          }
          if (results.length === 0) return undefined;
          if (results.length === 1) return results[0];
          return results;
        };
      }
    }

    this.exports = exportsObj;
  }
}

function validate(bytes: BufferSource): boolean {
  try {
    return hostValidate(toUint8Array(bytes));
  } catch {
    return false;
  }
}

function compile(bytes: BufferSource): Promise<WasmModule> {
  try {
    return PromiseResolve(new WasmModule(bytes));
  } catch (err) {
    return PromiseReject(err);
  }
}

function instantiate(
  source: BufferSource | WasmModule,
  importObject?: Record<string, Record<string, unknown>>,
): Promise<WasmInstance | { module: WasmModule; instance: WasmInstance }> {
  try {
    if (source instanceof WasmModule) {
      return PromiseResolve(new WasmInstance(source, importObject));
    }
    const mod = new WasmModule(source);
    const instance = new WasmInstance(mod, importObject);
    return PromiseResolve({ module: mod, instance });
  } catch (err) {
    return PromiseReject(err);
  }
}

export const WebAssembly = {
  Module: WasmModule,
  Instance: WasmInstance,
  Memory: WasmMemory,
  Global: WasmGlobal,
  Table: WasmTable,
  CompileError,
  LinkError,
  RuntimeError,
  validate,
  compile,
  instantiate,
};

ObjectDefineProperty(WebAssembly, Symbol.toStringTag, {
  __proto__: null,
  value: 'WebAssembly',
  configurable: true,
});

void hostMemorySyncFromJs;

export default { WebAssembly };
