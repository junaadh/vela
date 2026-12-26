// The WebAssembly JavaScript API over `vela:node/wasm` (wasmtime). Memories, tables,
// globals and tags are numbers to the host; functions are functions it makes.

import {
  compile as hostCompile,
  compileAsync,
  customSections,
  exceptionGet,
  exceptionNew,
  globalGet,
  globalMutable,
  globalNew,
  globalSet,
  instantiate as hostInstantiate,
  memoryBuffer,
  memoryGrow,
  memoryLimit,
  memoryNew,
  moduleExports,
  moduleImports,
  setup,
  tableGet,
  tableGrow,
  tableInfo,
  tableNew,
  tableSet,
  tagArity,
  tagNew,
  validate as hostValidate,
} from 'vela:node/wasm';
import { setWasmClone } from 'node:internal/uncloneable';
import { makeEnumerable } from 'node:internal/util';
import { isArrayBuffer, isTypedArray } from 'node:internal/util/types';

const {
  ArrayBuffer,
  ArrayFrom,
  ArrayPrototypePush,
  BigIntAsIntN,
  Error,
  ErrorCaptureStackTrace,
  MathTrunc,
  Number,
  NumberIsFinite,
  ObjectCreate,
  ObjectDefineProperty,
  ObjectFreeze,
  ObjectSetPrototypeOf,
  PromisePrototypeThen,
  PromiseReject,
  PromiseResolve,
  RangeError,
  SafeArrayIterator,
  SafeMap,
  SafeWeakMap,
  SharedArrayBuffer,
  String,
  StringFromCharCode,
  StringFromCodePoint,
  StringPrototypeCharCodeAt,
  StringPrototypeCodePointAt,
  StringPrototypeSubstring,
  SymbolToStringTag,
  TypeError,
  Uint8Array,
  Boolean,
  Symbol,
} = primordials;

declare function __vela_native(name: 'bufferPin', buffer: ArrayBuffer): void;
declare function __vela_native(name: 'bufferShare', source: ArrayBuffer, target: SharedArrayBuffer): void;
declare function __vela_native(name: 'classCall', target: object, mode: number): void;

type Kind = 'function' | 'table' | 'memory' | 'global' | 'tag';
type Imports = Record<string, Record<string, unknown>>;

interface ModuleExportDescriptor {
  name: string;
  kind: Kind;
}
interface ModuleImportDescriptor {
  module: string;
  name: string;
  kind: Kind;
}

const MAX_PAGES = 65536;
const MAX_ELEMENTS = 10000000;

/** The host's number for an object of each class; -1 for anything else. */
let memoryIdOf: (value: unknown) => number;
let globalIdOf: (value: unknown) => number;
let tableIdOf: (value: unknown) => number;
let tagIdOf: (value: unknown) => number;
let moduleIdOf: (value: unknown) => number;
let optionsOf: (value: unknown) => CompileOptions;
let hasExports: (value: object) => boolean;
let wasMade: (value: object) => boolean;
let isException: (value: unknown) => boolean;

/** `id`, the number of a method's `this`; `where` names the method. */
function receiver(where: string, name: string, id: number): number {
  if (id < 0) throw new TypeError(`${where}: Receiver is not a WebAssembly.${name}`);
  return id;
}

/** Passed to a constructor here to make an object for what the host has already. */
const adopt = Symbol('adopt');

const isObject = (value: unknown): value is object =>
  (typeof value === 'object' && value !== null) || typeof value === 'function';

/**
 * For a private field's initializer, which runs before the constructor does: throws when
 * the class was called without `new`.
 */
function made<T>(self: object | undefined, name: string, value: T): T {
  if (self === undefined) {
    throw new TypeError(`WebAssembly.${name}(): WebAssembly.${name} must be invoked with 'new'`);
  }
  return value;
}

/** The bytes `source` has now, or undefined when V8 does not take it for a buffer source. */
function bytesOf(source: unknown): Uint8Array | undefined {
  if (isTypedArray(source)) return new Uint8Array(source.buffer, source.byteOffset, source.byteLength);
  if (isArrayBuffer(source)) return new Uint8Array(source);
  return undefined;
}

/** Property `name` of a descriptor as an integer from `least` to `most` (WebIDL's EnforceRange). */
function limit(where: string, descriptor: object, name: string, least: number, most: number): number | undefined {
  const value: unknown = (descriptor as Record<string, unknown>)[name];
  if (value === undefined) return undefined;
  const property = `${where}: Property '${name}'`;
  const n = Number(value);
  if (!NumberIsFinite(n)) throw new TypeError(`${property} must be convertible to a valid number`);
  const whole = MathTrunc(n);
  if (whole < 0) throw new TypeError(`${property} must be non-negative`);
  if (whole > 4294967295) throw new TypeError(`${property} must be in the unsigned long range`);
  if (whole < least) throw new RangeError(`${property}: value ${whole} is below the lower bound ${least}`);
  if (whole > most) throw new RangeError(`${property}: value ${whole} is above the upper bound ${most}`);
  return whole;
}

/** The limits a memory's or table's descriptor gives; `maximum` is -1 without one. */
function limits(where: string, descriptor: object, most: number): { initial: number; maximum: number } {
  const initial = limit(where, descriptor, 'initial', 0, most);
  if (initial === undefined) throw new TypeError(`${where}: Property 'initial' is required`);
  return { initial, maximum: limit(where, descriptor, 'maximum', initial, 4294967295) ?? -1 };
}

/** An index or a count given to a method. */
function count(where: string, at: number, value: unknown): number {
  const n = Number(value);
  if (!NumberIsFinite(n)) throw new TypeError(`${where}: Argument ${at} must be convertible to a valid number`);
  const whole = MathTrunc(n);
  if (whole < 0) throw new TypeError(`${where}: Argument ${at} must be non-negative`);
  if (whole > 4294967295) throw new TypeError(`${where}: Argument ${at} must be in the unsigned long range`);
  return whole;
}

function errorClass(name: string): ErrorConstructor {
  const made = { [name]: class extends Error {} }[name] as ErrorConstructor;
  const hidden = { __proto__: null, writable: true, enumerable: false, configurable: true };
  ObjectDefineProperty(made.prototype, 'name', { ...hidden, value: name });
  ObjectDefineProperty(made.prototype, 'message', { ...hidden, value: '' });
  ObjectDefineProperty(made, 'length', { __proto__: null, value: 1, configurable: true });
  __vela_native('classCall', made, 2);
  return made;
}

const CompileError = errorClass('CompileError');
const LinkError = errorClass('LinkError');
const RuntimeError = errorClass('RuntimeError');

/** What JavaScript holds for the host's numbers: the same object for the same one. */
const objects = new SafeMap<number, object>();

class Memory {
  #id = made(this, 'Memory', -1);

  constructor(descriptor?: unknown, id?: number) {
    if (descriptor === adopt && id !== undefined) {
      this.#id = id;
      return;
    }
    const where = 'WebAssembly.Memory()';
    if (!isObject(descriptor)) throw new TypeError(`${where}: Argument 0 must be a memory descriptor`);
    const { initial, maximum } = limits(where, descriptor, MAX_PAGES);
    const shared = Boolean((descriptor as { shared?: unknown }).shared);
    if (shared && maximum < 0) {
      throw new TypeError(`${where}: If shared is true, maximum property should be defined.`);
    }
    this.#id = memoryNew(initial, maximum, shared);
    objects.set(this.#id, this);
  }

  static {
    memoryIdOf = (value) => (isObject(value) && #id in value ? value.#id : -1);
  }

  grow(delta: unknown): number {
    const where = 'WebAssembly.Memory.grow()';
    const id = receiver(where, 'Memory', memoryIdOf(this));
    const before = memoryGrow(id, count(where, 0, delta));
    if (before < 0) throw new RangeError(`${where}: Maximum memory size exceeded`);
    return before;
  }

  get buffer(): ArrayBufferLike {
    const id = receiver('WebAssembly.Memory.buffer', 'Memory', memoryIdOf(this));
    if (memoryLimit(id)[1]) return sharedBuffer(id);
    return pinned(memoryBuffer(id, -1));
  }

  toFixedLengthBuffer(): ArrayBufferLike {
    const id = receiver('WebAssembly.Memory.toFixedLengthBuffer()', 'Memory', memoryIdOf(this));
    if (memoryLimit(id)[1]) return sharedBuffer(id);
    return pinned(memoryBuffer(id, 0));
  }

  toResizableBuffer(): ArrayBufferLike {
    const id = receiver('WebAssembly.Memory.toResizableBuffer()', 'Memory', memoryIdOf(this));
    const [most, shared] = memoryLimit(id);
    if (shared) return sharedBuffer(id);
    return pinned(memoryBuffer(id, 1, new ArrayBuffer(0, { maxByteLength: most * 65536 })));
  }
}

/** The buffers of shared memories, by the memory's number. */
const sharedBuffers = new SafeMap<number, SharedArrayBuffer>();

/** A frozen buffer of the length memory `id` has now: one that grows gets a new one. */
function sharedBuffer(id: number): SharedArrayBuffer {
  const bytes = memoryBuffer(id, 0);
  const known = sharedBuffers.get(id);
  if (known !== undefined && known.byteLength === bytes.byteLength) return known;
  const buffer = new SharedArrayBuffer(0);
  __vela_native('bufferShare', bytes, buffer);
  ObjectFreeze(buffer);
  sharedBuffers.set(id, buffer);
  return buffer;
}

function pinned(buffer: ArrayBuffer): ArrayBuffer {
  __vela_native('bufferPin', buffer);
  return buffer;
}

const valueTypes = { __proto__: null, i32: true, i64: true, f32: true, f64: true, externref: true, anyfunc: true };

class Global {
  #id = made(this, 'Global', -1);

  constructor(descriptor?: unknown, value?: unknown) {
    if (descriptor === adopt) {
      this.#id = value as number;
      return;
    }
    const where = 'WebAssembly.Global()';
    if (!isObject(descriptor)) throw new TypeError(`${where}: Argument 0 must be a global descriptor`);
    const { mutable, value: type } = descriptor as { mutable?: unknown; value?: unknown };
    const name = String(type);
    if (!(name in valueTypes)) {
      throw new TypeError(`${where}: Descriptor property 'value' must be a WebAssembly type`);
    }
    this.#id = globalNew(name, Boolean(mutable), value);
    objects.set(this.#id, this);
  }

  static {
    globalIdOf = (value) => (isObject(value) && #id in value ? value.#id : -1);
  }

  valueOf(): unknown {
    return globalGet(receiver('WebAssembly.Global.valueOf()', 'Global', globalIdOf(this)));
  }

  get value(): unknown {
    return globalGet(receiver('get WebAssembly.Global.value)', 'Global', globalIdOf(this)));
  }

  set value(value: unknown) {
    const where = 'set WebAssembly.Global.value)';
    const id = receiver(where, 'Global', globalIdOf(this));
    if (!globalMutable(id)) throw new TypeError(`${where}: Can't set the value of an immutable global.`);
    globalSet(id, value);
  }
}

class Table {
  #id = made(this, 'Table', -1);

  constructor(descriptor?: unknown, value?: unknown) {
    if (descriptor === adopt) {
      this.#id = value as number;
      return;
    }
    const where = 'WebAssembly.Table()';
    if (!isObject(descriptor)) throw new TypeError(`${where}: Argument 0 must be a table descriptor`);
    const element = String((descriptor as { element?: unknown }).element);
    if (element !== 'anyfunc' && element !== 'externref') {
      throw new TypeError(`${where}: Descriptor property 'element' must be a WebAssembly reference type`);
    }
    const { initial, maximum } = limits(where, descriptor, MAX_ELEMENTS);
    this.#id = tableNew(element, initial, maximum, tableElement(where, element, value));
    objects.set(this.#id, this);
  }

  static {
    tableIdOf = (value) => (isObject(value) && #id in value ? value.#id : -1);
  }

  get length(): number {
    return tableInfo(receiver('WebAssembly.Table.length()', 'Table', tableIdOf(this)))[0];
  }

  grow(delta: unknown, value?: unknown): number {
    const where = 'WebAssembly.Table.grow()';
    const id = receiver(where, 'Table', tableIdOf(this));
    const more = count(where, 0, delta);
    const [length, type] = tableInfo(id);
    const checked = tableElement(where, type, value);
    const before = length + more > MAX_ELEMENTS ? -1 : tableGrow(id, more, checked);
    if (before < 0) throw new RangeError(`${where}: failed to grow table by ${more}`);
    return before;
  }

  set(index: unknown, value?: unknown): void {
    const where = 'WebAssembly.Table.set()';
    const id = receiver(where, 'Table', tableIdOf(this));
    const at = tableIndex(where, id, index);
    tableSet(id, at, tableElement(where, tableInfo(id)[1], value));
  }

  get(index: unknown): unknown {
    const where = 'WebAssembly.Table.get()';
    const id = receiver(where, 'Table', tableIdOf(this));
    return tableGet(id, tableIndex(where, id, index));
  }
}

/** `value` checked for a table of `type`. */
function tableElement(where: string, type: string, value: unknown): unknown {
  if (type === 'externref' || value === undefined || value === null || isExported(value)) return value;
  throw new TypeError(
    `${where}: Argument 1 is invalid for table: function-typed object must be null (if nullable) or a Wasm function object`,
  );
}

function tableIndex(where: string, table: number, value: unknown): number {
  const index = count(where, 0, value);
  const [length, type] = tableInfo(table);
  if (index >= length) {
    throw new RangeError(`${where}: invalid address ${index} in ${type} table of size ${length}`);
  }
  return index;
}

class Tag {
  #id = made(this, 'Tag', -1);

  constructor(descriptor?: unknown, id?: number) {
    if (descriptor === adopt && id !== undefined) {
      this.#id = id;
      return;
    }
    const where = 'WebAssembly.Tag()';
    if (!isObject(descriptor)) throw new TypeError(`${where}: Argument 0 must be a tag type`);
    const given = (descriptor as { parameters?: unknown }).parameters;
    if (!isObject(given)) throw new TypeError(`${where}: Argument 0 must be a tag type with 'parameters'`);
    const parameters: string[] = [];
    const length = Number((given as { length?: unknown }).length);
    for (let i = 0; i < length; i++) {
      const name = String((given as Record<number, unknown>)[i]);
      if (!(name in valueTypes)) {
        throw new TypeError(`${where}: Argument 0 parameter type at index #${i} must be a value type`);
      }
      ArrayPrototypePush(parameters, name);
    }
    this.#id = tagNew(parameters);
    objects.set(this.#id, this);
  }

  static {
    tagIdOf = (value) => (isObject(value) && #id in value ? value.#id : -1);
  }
}

class Exception {
  #made = made(this, 'Exception', true);
  #stack: string | undefined;

  static {
    wasMade = (value) => #made in value;
  }

  constructor(tag?: unknown, values?: unknown, options?: unknown) {
    if (tag === adopt) return;
    const where = 'WebAssembly.Exception()';
    const id = tagIdOf(tag);
    if (id < 0) throw new TypeError(`${where}: Argument 0 must be a WebAssembly tag`);
    if (tag === JSTag) throw new TypeError(`${where}: Argument 0 cannot be WebAssembly.JSTag`);
    if (!isObject(values)) throw new TypeError(`${where}: Exception values must be an iterable object`);
    const length: unknown = (values as { length?: unknown }).length;
    if (length === undefined) throw new TypeError(`${where}: Exception values argument has no length`);
    if (Number(length) !== tagArity(id)) {
      throw new TypeError(`${where}: Number of exception values does not match signature length`);
    }
    const given: unknown[] = [];
    for (let i = 0; i < Number(length); i++) ArrayPrototypePush(given, (values as Record<number, unknown>)[i]);
    exceptionNew(this, id, given);
    if (options === undefined) return;
    if (!isObject(options)) throw new TypeError(`${where}: Argument 2 is not an object`);
    if ((options as { traceStack?: unknown }).traceStack) {
      const holder: { stack?: string } = {};
      ErrorCaptureStackTrace(holder, Exception);
      this.#stack = holder.stack;
    }
  }

  static {
    isException = (value) => isObject(value) && #made in value;
  }

  getArg(tag: unknown, index: unknown): unknown {
    const where = 'WebAssembly.Exception.getArg()';
    const id = exceptionTag(where, this, tag);
    const at = Number(index);
    if (!NumberIsFinite(at)) throw new TypeError(`${where}: Index must be convertible to a valid number`);
    if (MathTrunc(at) < 0) throw new TypeError(`${where}: Index must be non-negative`);
    if (at > 4294967295) throw new TypeError(`${where}: Index must be in the unsigned long range`);
    if (!exceptionGet(this, id, -1)[0]) {
      throw new TypeError(`${where}: First argument does not match the exception tag`);
    }
    if (MathTrunc(at) >= tagArity(id)) throw new RangeError(`${where}: Index out of range`);
    return exceptionGet(this, id, MathTrunc(at))[1];
  }

  is(tag: unknown): boolean {
    return exceptionGet(this, exceptionTag('WebAssembly.Exception.is()', this, tag), -1)[0];
  }

  get stack(): string | undefined {
    return this.#stack;
  }
}

/** The number of `tag`, given to a method of `self`. */
function exceptionTag(where: string, self: unknown, tag: unknown): number {
  if (!isException(self)) throw new TypeError(`${where}: Receiver is not a WebAssembly.Exception`);
  const id = tagIdOf(tag);
  if (id < 0) throw new TypeError(`${where}: Argument 0 must be a WebAssembly.Tag`);
  return id;
}

/** ToNumber or ToBigInt of each of `values`, in order; the host converts the rest. */
function coerce(kinds: number[], values: unknown[]): unknown[] {
  for (let i = 0; i < kinds.length; i++) {
    if (kinds[i] === 0) values[i] = +(values[i] as number);
    else if (kinds[i] === 1) values[i] = BigIntAsIntN(64, values[i] as bigint);
  }
  return values;
}

function trap(message: string): Error {
  const error = new RuntimeError(message);
  ErrorCaptureStackTrace(error, trap);
  return error;
}

function list(values: unknown, wanted: number): unknown[] {
  if (!isObject(values)) throw new TypeError('multi-return value must be iterable');
  const all = ArrayFrom(values as Iterable<unknown>);
  if (all.length !== wanted) throw new TypeError('multi-return length mismatch');
  return all;
}

const JSTag = new Tag(adopt, setup(coerce, trap, () => new Exception(adopt), list));
objects.set(tagIdOf(JSTag), JSTag);

/** Functions wasm code exported. */
const exported = new SafeWeakMap<object, true>();
const isExported = (value: unknown): boolean => isObject(value) && exported.has(value);

function wrap(kind: Kind, id: number): object {
  const known = objects.get(id);
  if (known !== undefined) return known;
  const made = kind === 'memory' ? new Memory(adopt, id)
    : kind === 'table' ? new Table(adopt, id)
      : kind === 'global' ? new Global(adopt, id) : new Tag(adopt, id);
  objects.set(id, made);
  return made;
}

/** The bytes to compile; `where` names the caller in errors. */
function sourceBytes(where: string, source: unknown, wanted = 'a buffer source'): Uint8Array {
  const bytes = bytesOf(source);
  if (bytes === undefined) throw new TypeError(`${where}: Argument 0 must be ${wanted}`);
  if (!codeGenerationAllowed()) {
    throw new CompileError(`${where}: Wasm code generation disallowed by embedder`);
  }
  if (bytes.byteLength === 0) throw new CompileError(`${where}: BufferSource argument is empty`);
  return bytes;
}

/** The module in what the host's compiler gave. */
function compiled(where: string, [id, message]: [module: number, message: string]): number {
  if (id < 0) throw new CompileError(`${where}: ${message}`);
  return id;
}

/** What a module compiled with options takes from the engine: the functions of `wasm:js-string`,
 * and from the module named, strings that are their own names. */
interface CompileOptions {
  jsString: boolean;
  constants: string | undefined;
}
const plain: CompileOptions = { jsString: false, constants: undefined };

function compileOptions(options: unknown): CompileOptions {
  if (!isObject(options)) return plain;
  const { builtins, importedStringConstants: constants } = options as { builtins?: unknown; importedStringConstants?: unknown };
  let jsString = false;
  if (isObject(builtins)) {
    for (const name of new SafeArrayIterator(ArrayFrom(builtins as Iterable<unknown>))) jsString ||= String(name) === 'js-string';
  }
  return { jsString, constants: constants === undefined || constants === null ? undefined : String(constants) };
}

/** The value the engine has for an import of a module compiled with `options`. */
function provided(options: CompileOptions, module: string, name: string): unknown {
  if (options.jsString && module === 'wasm:js-string') return jsString[name];
  return options.constants === module ? name : undefined;
}

function stringOr(value: unknown): string {
  if (typeof value !== 'string') throw new RuntimeError('illegal cast');
  return value;
}

/** The `js-string` builtins but those over arrays of the garbage collector. */
const jsString: Record<string, unknown> = {
  __proto__: null,
  test: (value: unknown) => (typeof value === 'string' ? 1 : 0),
  cast: stringOr,
  fromCharCode: (code: number) => StringFromCharCode(code),
  fromCodePoint: (code: number) => {
    if (code >>> 0 > 0x10ffff) throw new RuntimeError('invalid code point');
    return StringFromCodePoint(code);
  },
  charCodeAt: (value: unknown, at: number) => {
    const text = stringOr(value);
    if (at >>> 0 >= text.length) throw new RuntimeError('string offset out of bounds');
    return StringPrototypeCharCodeAt(text, at);
  },
  codePointAt: (value: unknown, at: number) => {
    const text = stringOr(value);
    if (at >>> 0 >= text.length) throw new RuntimeError('string offset out of bounds');
    return StringPrototypeCodePointAt(text, at);
  },
  length: (value: unknown) => stringOr(value).length,
  concat: (left: unknown, right: unknown) => stringOr(left) + stringOr(right),
  substring: (value: unknown, start: number, end: number) => {
    const text = stringOr(value);
    const from = start >>> 0;
    const to = end >>> 0;
    return from > to || from > text.length ? '' : StringPrototypeSubstring(text, from, to);
  },
  equals: (left: unknown, right: unknown) =>
    ((left === null ? left : stringOr(left)) === (right === null ? right : stringOr(right)) ? 1 : 0),
  compare: (left: unknown, right: unknown) => {
    const a = stringOr(left);
    const b = stringOr(right);
    return a === b ? 0 : a < b ? -1 : 1;
  },
};

/** What the module's source object is by, as other kinds of modules may have. */
class AbstractModuleSource {
  constructor() {
    throw new TypeError('Illegal invocation');
  }

  get [SymbolToStringTag](): string | undefined {
    return moduleIdOf(this) >= 0 ? 'WebAssembly.Module' : undefined;
  }
}
__vela_native('classCall', AbstractModuleSource, 1);

class Module {
  #id = made(this, 'Module', -1);
  #options = plain;

  constructor(source?: unknown, id?: unknown, options?: CompileOptions) {
    if (source === adopt) {
      this.#id = id as number;
      this.#options = options ?? plain;
      return;
    }
    const where = 'WebAssembly.Module()';
    this.#options = compileOptions(id);
    this.#id = compiled(where, hostCompile(sourceBytes(where, source)));
  }

  static {
    moduleIdOf = (value) => (isObject(value) && #id in value ? value.#id : -1);
    optionsOf = (value) => (isObject(value) && #options in value ? value.#options : plain);
  }

  static imports(module: unknown): ModuleImportDescriptor[] {
    const flat = moduleImports(moduleId('WebAssembly.Module.imports()', module));
    const out: ModuleImportDescriptor[] = [];
    const options = optionsOf(module);
    for (let i = 0; i < flat.length; i += 3) {
      if (provided(options, flat[i], flat[i + 1]) !== undefined) continue;
      ArrayPrototypePush(out, { module: flat[i], name: flat[i + 1], kind: flat[i + 2] as Kind });
    }
    return out;
  }

  static exports(module: unknown): ModuleExportDescriptor[] {
    const flat = moduleExports(moduleId('WebAssembly.Module.exports()', module));
    const out: ModuleExportDescriptor[] = [];
    for (let i = 0; i < flat.length; i += 2) {
      ArrayPrototypePush(out, { name: flat[i], kind: flat[i + 1] as Kind });
    }
    return out;
  }

  static customSections(module: unknown, name: unknown): ArrayBuffer[] {
    const where = 'WebAssembly.Module.customSections()';
    const id = moduleId(where, module);
    if (name === undefined) throw new TypeError(`${where}: Argument 1 is required`);
    return customSections(id, String(name));
  }
}


function moduleId(where: string, module: unknown): number {
  const id = moduleIdOf(module);
  if (id < 0) throw new TypeError(`${where}: Argument 0 must be a WebAssembly.Module`);
  return id;
}

/** The exports of a new instance of module `id`; `where` names the caller in errors. */
function instantiateFor(where: string, id: number, imports: unknown, options = plain): object {
  if (imports !== undefined && !isObject(imports)) {
    throw new TypeError(`${where}: Argument 1 must be an object`);
  }
  const wanted = moduleImports(id);
  let asks = false;
  for (let i = 0; i < wanted.length && !asks; i += 3) asks = provided(options, wanted[i], wanted[i + 1]) === undefined;
  if (asks && imports === undefined) {
    throw new TypeError(`${where}: Imports argument must be present and must be an object`);
  }
  const values: unknown[] = [];
  for (let i = 0; i < wanted.length; i += 3) {
    const own = provided(options, wanted[i], wanted[i + 1]);
    if (own !== undefined) {
      ArrayPrototypePush(values, own);
      continue;
    }
    const from = (imports as Imports)[wanted[i]];
    if (!isObject(from)) {
      throw new TypeError(`${where}: Import #${i / 3} "${wanted[i]}": module is not an object or function`);
    }
    ArrayPrototypePush(values, from[wanted[i + 1]]);
  }
  const ids: number[] = [];
  for (let i = 0; i < values.length; i++) {
    const kind = wanted[i * 3 + 2];
    const value = values[i];
    ArrayPrototypePush(ids, kind === 'memory' ? memoryIdOf(value) : kind === 'table' ? tableIdOf(value)
      : kind === 'global' ? globalIdOf(value) : kind === 'tag' ? tagIdOf(value) : -1);
  }
  const [wrong, made] = hostInstantiate(id, values, ids);
  if (wrong !== '') throw new LinkError(`${where}: ${wrong}`);
  const names = moduleExports(id);
  const exports: Record<string, unknown> = ObjectCreate(null);
  for (let i = 0; i < made.length; i++) {
    const item = made[i];
    if (typeof item === 'number') {
      exports[names[i * 2]] = wrap(names[i * 2 + 1] as Kind, item);
    } else {
      exported.set(item, true);
      exports[names[i * 2]] = item;
    }
  }
  return ObjectFreeze(exports);
}


class Instance {
  #exports: object = made(this, 'Instance', {});

  constructor(module?: unknown, imports?: unknown, exports?: object) {
    if (module === adopt && exports !== undefined) {
      this.#exports = exports;
      return;
    }
    const where = 'WebAssembly.Instance()';
    this.#exports = instantiateFor(where, moduleId(where, module), imports, optionsOf(module));
  }

  static {
    hasExports = (value) => #exports in value;
  }

  get exports(): object {
    if (!(#exports in this)) {
      throw new TypeError('WebAssembly.Instance.exports(): Receiver is not a WebAssembly.Instance');
    }
    return this.#exports;
  }
}

function validate(source?: unknown): boolean {
  const bytes = bytesOf(source);
  if (bytes === undefined) throw new TypeError('WebAssembly.validate(): Argument 0 must be a buffer source');
  return hostValidate(bytes);
}

function compile(source?: unknown, options?: unknown): Promise<Module> {
  const where = 'WebAssembly.compile()';
  try {
    const given = compileOptions(options);
    return PromisePrototypeThen(compileAsync(sourceBytes(where, source)), (made) => new Module(adopt, compiled(where, made), given));
  } catch (error) {
    return PromiseReject(error);
  }
}

/** [compileStreaming]'s and [instantiateStreaming]'s module. */
async function streamed(where: string, source: unknown): Promise<number> {
  if (!codeGenerationAllowed()) {
    throw new CompileError(`${where}: Wasm code generation disallowed by embedder`);
  }
  // Loads `fetch`: only for programs that stream.
  const { responseBytes } = require('node:internal/wasm_web_api') as typeof import('node:internal/wasm_web_api');
  return compiled(where, await compileAsync(await responseBytes(source)));
}

async function compileStreaming(source?: unknown, options?: unknown): Promise<Module> {
  const given = compileOptions(options);
  return new Module(adopt, await streamed('WebAssembly.compileStreaming()', source), given);
}

async function instantiateStreaming(source?: unknown, imports?: unknown, options?: unknown): Promise<Instantiated> {
  const where = 'WebAssembly.instantiateStreaming()';
  if (imports !== undefined && !isObject(imports)) {
    throw new TypeError(`${where}: Argument 1 must be an object`);
  }
  const given = compileOptions(options);
  const module = await streamed(where, source);
  // V8 names `instantiate` in what this throws.
  const exports = instantiateFor('WebAssembly.instantiate()', module, imports, given);
  return { module: new Module(adopt, module, given), instance: new Instance(adopt, undefined, exports) };
}

type Instantiated = Instance | { module: Module; instance: Instance };

function instantiate(source?: unknown, imports?: unknown, options?: unknown): Promise<Instantiated> {
  const where = 'WebAssembly.instantiate()';
  try {
    if (imports !== undefined && !isObject(imports)) {
      throw new TypeError(`${where}: Argument 1 must be an object`);
    }
    const id = moduleIdOf(source);
    if (id >= 0) return PromiseResolve(new Instance(adopt, undefined, instantiateFor(where, id, imports, optionsOf(source))));
    const given = compileOptions(options);
    const bytes = sourceBytes(where, source, 'a buffer source or a WebAssembly.Module object');
    return PromisePrototypeThen(compileAsync(bytes), (made) => {
      const module = compiled(where, made);
      const instance = new Instance(adopt, undefined, instantiateFor(where, module, imports, given));
      return { module: new Module(adopt, module, given), instance };
    });
  } catch (error) {
    return PromiseReject(error);
  }
}

function codeGenerationAllowed(): boolean {
  return internalBinding('contextify').allowsWasm();
}

export const WebAssembly: Record<string, unknown> = {};

const hidden = { __proto__: null, writable: true, enumerable: false, configurable: true };
const shown = { __proto__: null, writable: true, enumerable: true, configurable: true };

ObjectDefineProperty(WebAssembly, 'compile', { ...shown, value: compile });
ObjectDefineProperty(WebAssembly, 'validate', { ...shown, value: validate });
ObjectDefineProperty(WebAssembly, 'instantiate', { ...shown, value: instantiate });

const classes = { Module, Instance, Table, Memory, Global, Tag, Exception };
const lengths = { Module: 1, Instance: 1, Table: 1, Memory: 1, Global: 1, Tag: 1, Exception: 2 };
const methods = {
  Module: [],
  Instance: ['exports'],
  Table: ['length', 'grow', 'set', 'get'],
  Memory: ['grow', 'buffer', 'toFixedLengthBuffer', 'toResizableBuffer'],
  Global: ['valueOf', 'value'],
  Tag: [],
  Exception: ['is', 'getArg', 'stack'],
};
for (const name of ['Module', 'Instance', 'Table', 'Memory', 'Global', 'Tag', 'Exception'] as const) {
  const made = classes[name];
  __vela_native('classCall', made, 1);
  ObjectDefineProperty(made, 'length', { __proto__: null, value: lengths[name], configurable: true });
  makeEnumerable(made.prototype, methods[name]);
  ObjectDefineProperty(made.prototype, SymbolToStringTag, { __proto__: null, value: `WebAssembly.${name}`, configurable: true });
  ObjectDefineProperty(WebAssembly, name, { ...hidden, value: made });
  if (name === 'Tag') ObjectDefineProperty(WebAssembly, 'JSTag', { __proto__: null, value: JSTag, configurable: true });
}
ObjectSetPrototypeOf(Module, AbstractModuleSource);
ObjectSetPrototypeOf(Module.prototype, AbstractModuleSource.prototype);
makeEnumerable(Module, ['imports', 'exports', 'customSections']);
for (const method of [Table.prototype.set, Table.prototype.grow]) {
  ObjectDefineProperty(method, 'length', { __proto__: null, value: 1, configurable: true });
}
for (const method of [compile, instantiate]) {
  ObjectDefineProperty(method, 'length', { __proto__: null, value: 1, configurable: true });
}

ObjectDefineProperty(WebAssembly, 'CompileError', { ...hidden, value: CompileError });
ObjectDefineProperty(WebAssembly, 'LinkError', { ...hidden, value: LinkError });
ObjectDefineProperty(WebAssembly, 'RuntimeError', { ...hidden, value: RuntimeError });
for (const [name, value] of [['compileStreaming', compileStreaming], ['instantiateStreaming', instantiateStreaming]] as const) {
  ObjectDefineProperty(value, 'length', { __proto__: null, value: 1, configurable: true });
  ObjectDefineProperty(WebAssembly, name, { ...shown, value });
}
ObjectDefineProperty(WebAssembly, SymbolToStringTag, { __proto__: null, value: 'WebAssembly', configurable: true });

// A module and a shared memory are the same one behind another object.
setWasmClone((value) => {
  const module = moduleIdOf(value);
  if (module >= 0) return new Module(adopt, module, optionsOf(value));
  const memory = memoryIdOf(value);
  if (memory >= 0) return memoryLimit(memory)[1] ? new Memory(adopt, memory) : null;
  return tableIdOf(value) >= 0 || globalIdOf(value) >= 0 || tagIdOf(value) >= 0 || hasExports(value) || wasMade(value)
    ? null : undefined;
});

export { Global, Instance, LinkError, Module };
export default { WebAssembly };
