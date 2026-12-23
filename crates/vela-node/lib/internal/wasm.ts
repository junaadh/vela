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
  tableElements as hostTableElements,
} from 'vela:node/wasm';
import { hideOwnFunctions } from 'node:internal/namespace';
import { makeEnumerable } from 'node:internal/util';

declare function __vela_native(name: 'bufferDetach', buffer: ArrayBuffer): void;
declare function __vela_native(name: 'bufferPin', buffer: ArrayBuffer): void;

function memoryBuffer(byteLength: number): ArrayBuffer {
  const buffer = new ArrayBuffer(byteLength);
  __vela_native('bufferPin', buffer);
  return buffer;
}

const {
  ArrayBuffer,
  Error,
  MathMax,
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
      this.#buffer = memoryBuffer(descriptor._byteLength);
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
      this.#buffer = memoryBuffer(initial * 65536);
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
    // wasm-bindgen caches views until growth detaches the old buffer.
    const next = memoryBuffer(newByteLen);
    __vela_native('bufferDetach', this.#buffer);
    this.#buffer = next;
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
      this._resizeFromHost(newBytes);
      return prev;
    }
    const prevPages = this.#buffer.byteLength / 65536;
    const nextPages = prevPages + pages;
    if (nextPages > 65536 || (this.#maximum !== undefined && nextPages > this.#maximum)) {
      throw new RangeError('WebAssembly.Memory.grow(): Unable to grow memory');
    }
    const nextBuf = memoryBuffer(nextPages * 65536);
    const nextView = new Uint8Array(nextBuf);
    nextView.set(this.#view);
    __vela_native('bufferDetach', this.#buffer);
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

/** Calls what a table or export names, as the JS API calls a wasm function. */
type WasmInvoke = (index: number, args: unknown[]) => unknown;

class WasmTable {
  #elements: unknown[];
  #instId = 0;
  #name = '';
  #invoke: WasmInvoke | null = null;
  #wrappers: Map<number, unknown> = new Map();

  constructor(
    descriptor:
      | { element: string; initial: number; maximum?: number }
      | { _instId: number; _name: string; _invoke: WasmInvoke },
  ) {
    if ('_instId' in descriptor) {
      this.#elements = [];
      this.#instId = descriptor._instId;
      this.#name = descriptor._name;
      this.#invoke = descriptor._invoke;
      return;
    }
    const initial = Number(descriptor?.initial ?? 0);
    this.#elements = new Array(initial).fill(null);
  }

  get length(): number {
    if (this.#invoke !== null) {
      return MathMax(hostTableElements(this.#instId, this.#name).length, this.#elements.length);
    }
    return this.#elements.length;
  }

  get(index: number): unknown {
    if (this.#invoke === null) return this.#elements[index];
    const own = this.#elements[index];
    if (own !== undefined && own !== null) return own;
    const present = hostTableElements(this.#instId, this.#name);
    if (index < 0 || index >= present.length) {
      throw new RangeError('WebAssembly.Table.get(): invalid address ' + index + ' in funcref table of size ' + present.length);
    }
    if (present[index] !== 1) return null;
    let wrapper = this.#wrappers.get(index);
    if (wrapper === undefined) {
      const invoke = this.#invoke;
      wrapper = (...args: unknown[]): unknown => invoke(index, args);
      this.#wrappers.set(index, wrapper);
    }
    return wrapper;
  }

  set(index: number, value: unknown): void {
    this.#elements[index] = value;
  }

  grow(delta: number, value: unknown = null): number {
    const prev = this.length;
    for (let i = this.#elements.length; i < prev; i++) {
      this.#elements[i] = null;
    }
    for (let i = 0; i < delta; i++) {
      this.#elements.push(value);
    }
    return prev;
  }
}

class WasmModule {
  _id: number;

  constructor(bytes: BufferSource) {
    // Look the hook up on each construction. The module may first load while a
    // `vm` sandbox is active, and that sandbox's `globalThis` does not carry it.
    const allowed = wasmCodeGenerationAllowed();
    if (allowed === false) {
      throw new CompileError('Wasm code generation disallowed by embedder');
    }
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

    const invoke = (name: string, tableIndex: number, rawArgs: unknown[]): unknown => {
      const numArgs: number[] = [];
      for (let j = 0; j < rawArgs.length; j++) {
        numArgs.push(Number(rawArgs[j]));
      }
      const view = primaryMemory ? primaryMemory._view() : undefined;
      const [callOk, callErr, results, newMemBytes] = hostCallFunc(
        instId,
        name,
        tableIndex,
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

    const exportsObj: Record<string, unknown> = ObjectCreate(null);
    for (let i = 0; i < expList.length; i += 2) {
      const name = expList[i];
      const kind = expList[i + 1];
      if (kind === 'memory') {
        exportsObj[name] = name === primaryMemName && primaryMemory
          ? primaryMemory
          : new WasmMemory({ _instId: instId, _name: name, _byteLength: primaryMemBytes });
      } else if (kind === 'table') {
        exportsObj[name] = new WasmTable({
          _instId: instId,
          _name: name,
          _invoke: (index: number, args: unknown[]): unknown => invoke(name, index, args),
        });
      } else if (kind === 'global') {
        exportsObj[name] = new WasmGlobal({ _instId: instId, _name: name });
      } else if (kind === 'function') {
        exportsObj[name] = (...rawArgs: unknown[]): unknown => invoke(name, -1, rawArgs);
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
  compile,
  validate,
  instantiate,
  Module: WasmModule,
  Instance: WasmInstance,
  Table: WasmTable,
  Memory: WasmMemory,
  Global: WasmGlobal,
  CompileError,
  LinkError,
  RuntimeError,
};
for (const name of ['Module', 'Instance', 'Table', 'Memory', 'Global'] as const) {
  ObjectDefineProperty(WebAssembly[name], 'name', { __proto__: null, value: name, configurable: true });
}
for (const made of [WasmInstance, WasmGlobal, instantiate]) {
  ObjectDefineProperty(made, 'length', { __proto__: null, value: 1, configurable: true });
}
hideOwnFunctions(WebAssembly, (name) => name === 'validate' || name === 'compile' || name === 'instantiate');
makeEnumerable(WebAssembly, ['compile', 'instantiate', 'validate']);

ObjectDefineProperty(WebAssembly, Symbol.toStringTag, {
  __proto__: null,
  value: 'WebAssembly',
  configurable: true,
});

void hostMemorySyncFromJs;

function wasmCodeGenerationAllowed(): boolean {
  const hook = (globalThis as Record<string, unknown>).__velaWasmCodeGenAllowed;
  if (typeof hook === 'function') return (hook as () => boolean)();
  // A vm sandbox hides the hook on `globalThis`. The prelude still exposes the
  // same function as a free name, and that lookup reaches the real global.
  const freeHook = typeof __velaWasmCodeGenAllowed === 'function' ? __velaWasmCodeGenAllowed : undefined;
  if (typeof freeHook === 'function') return freeHook();
  return true;
}

export default { WebAssembly };
