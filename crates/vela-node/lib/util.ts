// Ported from Node.js v26.12.1, lib/util.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports` (the object as the default export, its members by name),
// and host functions where Node calls into C++ (`vela:node/util`).

// Copyright Joyent, Inc. and other Node contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.

import {
  ErrnoException,
  ExceptionWithHostPort,
  codes,
  isErrorStackTraceLimitWritable,
} from 'node:internal/errors';
import {
  format,
  formatWithOptions,
  inspect,
  stripVTControlCharacters,
} from 'node:internal/util/inspect';
import type { InspectColor } from 'node:internal/util/inspect';
import { debuglog } from 'node:internal/util/debuglog';
import {
  validateBoolean,
  validateFunction,
  validateNumber,
  validateString,
  validateOneOf,
  validateObject,
  validateInteger,
} from 'node:internal/validators';
import types, { isPromise } from 'node:internal/util/types';
import {
  convertProcessSignalToExitCode,
  deprecate as internalDeprecate,
  getLazy,
  getSystemErrorMap,
  getSystemErrorName as internalErrorName,
  getSystemErrorMessage as internalErrorMessage,
  promisify,
  kEmptyObject,
} from 'node:internal/util';
const {
  getCallSites: bindingGetCallSites,
  markPromiseAsHandled: bindingMarkPromiseAsHandled,
} = internalBinding('util');
import type { CallSite } from '../typings/internalBinding/util';
import { parseEnv as hostParseEnv } from 'vela:node/process';

const {
  ArrayIsArray,
  ArrayPrototypePop,
  ArrayPrototypePush,
  Error,
  ErrorCaptureStackTrace,
  FunctionPrototypeBind,
  NumberIsSafeInteger,
  NumberParseInt,
  ObjectCreate,
  ObjectDefineProperties,
  ObjectDefineProperty,
  ObjectGetOwnPropertyDescriptors,
  ObjectGetOwnPropertyNames,
  ObjectKeys,
  ObjectSetPrototypeOf,
  ObjectValues,
  ReflectApply,
  ReflectGet,
  ReflectSet,
  RegExpPrototypeExec,
  SafeMap,
  StringPrototypeSlice,
  StringPrototypeToWellFormed,
  TypeError,
} = primordials;

const {
  ERR_FALSY_VALUE_REJECTION,
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_OUT_OF_RANGE,
} = codes;

/** Node's `require('internal/streams/utils')`, the part `styleText` uses. */
interface InternalStreamsUtils {
  isReadableStream(stream: unknown): boolean;
  isWritableStream(stream: unknown): boolean;
  isNodeStream(stream: unknown): boolean;
}

/** Node's `require('internal/options')`, the part this module uses. */
interface InternalOptions {
  getOptionValue(name: string): unknown;
}

/** Node's `require('internal/abort_controller')`, the part this module gives out. */
interface InternalAbortController {
  transferableAbortSignal: Function;
  transferableAbortController: Function;
  aborted: Function;
}

/** A source map's entry for a position (Node's `SourceMap.prototype.findEntry`). */
interface SourceMapEntry {
  name?: string;
  originalSource?: string;
  originalLine: number;
  originalColumn: number;
}

/** Node's `require('internal/source_map/source_map_cache')`, the part this module uses. */
interface SourceMapCache {
  findSourceMap(scriptName: string): { findEntry(line: number, column: number): SourceMapEntry } | undefined;
}

/** A module whose members `defineLazyProperties` gives out: its namespace, by name. */
interface LazyModule {
  readonly [name: string]: unknown;
}

/** `util.debounce` and `util.throttle`: modules whose `module.exports` is the function. */
interface FunctionModule {
  readonly default: Function;
}

let utilColors: typeof import('node:internal/util/colors').default | undefined;
function lazyUtilColors(): typeof import('node:internal/util/colors').default {
  utilColors ??= require('node:internal/util/colors').default;
  return utilColors;
}

// Vela: Node requires these when the module loads; they are only used in functions, so
// they are required the first time those run (nothing a program sees changes).
let streamsUtils: InternalStreamsUtils | undefined;
function lazyStreamsUtils(): InternalStreamsUtils {
  streamsUtils ??= require('node:internal/streams/utils') as InternalStreamsUtils;
  return streamsUtils;
}

let internalOptions: InternalOptions | undefined;
function getOptionValue(name: string): unknown {
  internalOptions ??= require('node:internal/options') as InternalOptions;
  return internalOptions.getOptionValue(name);
}

let abortController: InternalAbortController | undefined;

function lazyAbortController(): InternalAbortController {
  abortController ??= require('node:internal/abort_controller') as InternalAbortController;
  return abortController;
}

let internalDeepEqual: typeof import('node:internal/util/comparisons').isDeepStrictEqual | undefined;
let internalPartialDeepEqual: typeof import('node:internal/util/comparisons').isPartialStrictEqual | undefined;

// Pre-computed ANSI escape code constants
const kEscape = '\x1b[';
const kEscapeEnd = 'm';

// Codes for dim (2) and bold (1) - these share close code 22
const kDimCode = 2;
const kBoldCode = 1;

// Close sequence for 24-bit foreground colors (reset to default foreground)
const kHexCloseSeq = kEscape + '39' + kEscapeEnd;

/** A style's escape sequences: what opens it, what closes it. */
interface Style {
  __proto__?: null;
  openSeq: string;
  closeSeq: string;
  /** Whether the close code is shared (dim and bold), so it is kept when reopening. */
  keepClose?: boolean;
}

/** The styles of `inspect.colors`, by name. */
type StyleCache = Record<string, Style | undefined>;

let styleCache: StyleCache | undefined;

const kHexStyleCacheMax = 256;

let hexStyleCache: Map<string, Style> | undefined;

function getHexStyleCache(): Map<string, Style> {
  hexStyleCache ??= new SafeMap();
  return hexStyleCache;
}

function codesToStyle(codes: InspectColor | undefined): Style {
  // Vela: `styleText` passes a name `inspect.colors` has without a color when a program
  // set one so; Node then fails reading `codes[0]`, with this TypeError.
  if (codes === undefined)
    throw new TypeError("Cannot read properties of undefined (reading '0')");
  const openNum = codes[0];
  return {
    __proto__: null,
    openSeq: kEscape + openNum + kEscapeEnd,
    closeSeq: kEscape + codes[1] + kEscapeEnd,
    keepClose: openNum === kDimCode || openNum === kBoldCode,
  };
}

function getStyleCache(): StyleCache {
  if (styleCache === undefined) {
    // Vela: Node's `{ __proto__: null }`, the same null-prototype object.
    const cache: StyleCache = ObjectCreate(null);
    styleCache = cache;
    const colors = inspect.colors;
    for (const key of ObjectGetOwnPropertyNames(colors)) {
      const codes = colors[key];
      if (codes) {
        cache[key] = codesToStyle(codes);
      }
    }
    return cache;
  }
  return styleCache;
}

/**
 * Returns the cached ANSI escape sequences for a hex color.
 * Computes and caches on first use to avoid repeated Buffer allocations.
 * @param hex A valid hex color string (#RGB or #RRGGBB)
 */
function getHexStyle(hex: string): Style {
  const cache = getHexStyleCache();
  const cached = cache.get(hex);
  if (cached !== undefined) return cached;
  const { 0: r, 1: g, 2: b } = hexToRgb(hex);
  const style: Style = {
    __proto__: null,
    openSeq: kEscape + rgbToAnsi24Bit(r, g, b) + kEscapeEnd,
    closeSeq: kHexCloseSeq,
  };
  if (cache.size >= kHexStyleCacheMax) {
    // The oldest entry (the cache is full, so there is one).
    const oldest = cache.keys().next();
    if (!oldest.done) cache.delete(oldest.value);
  }
  cache.set(hex, style);
  return style;
}

function replaceCloseCode(str: string, closeSeq: string, openSeq: string, keepClose: boolean | undefined): string {
  const closeLen = closeSeq.length;
  let index = str.indexOf(closeSeq);
  if (index === -1) return str;

  let result = '';
  let lastIndex = 0;
  const replacement = keepClose ? closeSeq + openSeq : openSeq;

  do {
    const afterClose = index + closeLen;
    if (afterClose < str.length) {
      result += str.slice(lastIndex, index) + replacement;
      lastIndex = afterClose;
    } else {
      break;
    }
    index = str.indexOf(closeSeq, lastIndex);
  } while (index !== -1);

  return result + str.slice(lastIndex);
}

// Matches #RGB or #RRGGBB
const hexColorRegExp = /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/;

/**
 * Parses a hex color string into RGB components.
 * Supports both 3-digit (#RGB) and 6-digit (#RRGGBB) formats.
 * @param hex A valid hex color string
 * @returns The RGB components
 */
function hexToRgb(hex: string): [r: number, g: number, b: number] {
  // Normalize to 6 digits
  let hexStr;
  if (hex.length === 4) {
    // Expand #RGB to #RRGGBB
    hexStr = hex[1] + hex[1] + hex[2] + hex[2] + hex[3] + hex[3];
  } else if (hex.length === 7) {
    hexStr = StringPrototypeSlice(hex, 1);
  } else {
    throw new ERR_OUT_OF_RANGE('hex', '#RGB or #RRGGBB', hex);
  }

  // TODO(araujogui): use Uint8Array.fromHex
  // Vela: Node's `Buffer.from(hexStr, 'hex')`; every caller has checked the digits, so the
  // three bytes are the three pairs read as hex numbers.
  return [
    NumberParseInt(StringPrototypeSlice(hexStr, 0, 2), 16),
    NumberParseInt(StringPrototypeSlice(hexStr, 2, 4), 16),
    NumberParseInt(StringPrototypeSlice(hexStr, 4, 6), 16),
  ];
}

/**
 * Generates the ANSI TrueColor (24-bit) escape sequence for a foreground color.
 * @param r Red component (0-255)
 * @param g Green component (0-255)
 * @param b Blue component (0-255)
 * @returns The ANSI escape sequence
 */
function rgbToAnsi24Bit(r: number, g: number, b: number): string {
  return `38;2;${r};${g};${b}`;
}

/** `styleText`'s options. */
export interface StyleTextOptions {
  /** Whether to check that `stream` is a stream, and to style only if it takes colors. */
  validateStream?: boolean;
  /** The stream the text is for (`process.stdout` by default). */
  stream?: VelaWriteStream;
}

/**
 * @param format
 * @param text
 * @param options
 */
function styleText(format: string | string[], text: string, options?: StyleTextOptions): string {
  const validateStream = options?.validateStream ?? true;

  // Fast path: single format string with validateStream=false
  if (!validateStream && typeof format === 'string' && typeof text === 'string') {
    const cache = getStyleCache();
    if (format === 'none') return text;
    const style = cache[format];
    if (style !== undefined) {
      const processed = replaceCloseCode(text, style.closeSeq, style.openSeq, style.keepClose);
      return style.openSeq + processed + style.closeSeq;
    }

    if (format[0] === '#') {
      let hexStyle = getHexStyleCache().get(format);
      if (hexStyle === undefined && RegExpPrototypeExec(hexColorRegExp, format) !== null) {
        hexStyle = getHexStyle(format);
      }
      if (hexStyle !== undefined) {
        const processed = replaceCloseCode(text, hexStyle.closeSeq, hexStyle.openSeq, false);
        return hexStyle.openSeq + processed + hexStyle.closeSeq;
      }
    }
  }

  validateString(text, 'text');
  if (options !== undefined) {
    validateObject(options, 'options');
  }
  validateBoolean(validateStream, 'options.validateStream');

  let skipColorize;
  if (validateStream) {
    const stream = options?.stream ?? process.stdout;
    const { isReadableStream, isWritableStream, isNodeStream } = lazyStreamsUtils();
    if (
      !isReadableStream(stream) &&
      !isWritableStream(stream) &&
      !isNodeStream(stream)
    ) {
      throw new ERR_INVALID_ARG_TYPE('stream', ['ReadableStream', 'WritableStream', 'Stream'], stream);
    }
    skipColorize = !lazyUtilColors().shouldColorize(stream);
  }

  const formatArray = ArrayIsArray(format) ? format : [format];
  const colors = inspect.colors;

  let openCodes = '';
  let closeCodes = '';
  let processedText = text;

  for (const key of formatArray) {
    if (key === 'none') continue;

    if (typeof key === 'string' && key[0] === '#') {
      if (RegExpPrototypeExec(hexColorRegExp, key) === null) {
        throw new ERR_INVALID_ARG_VALUE('format', key,
                                        'must be a valid hex color (#RGB or #RRGGBB)');
      }
      if (skipColorize) continue;
      const { 0: r, 1: g, 2: b } = hexToRgb(key);
      const hexOpenSeq = kEscape + rgbToAnsi24Bit(r, g, b) + kEscapeEnd;
      openCodes += hexOpenSeq;
      closeCodes = kHexCloseSeq + closeCodes;
      processedText = replaceCloseCode(processedText, kHexCloseSeq, hexOpenSeq, false);
      continue;
    }

    const codes = colors[key];
    if (!codes) {
      validateOneOf(key, 'format', ObjectGetOwnPropertyNames(inspect.colors));
    }
    const { openSeq, closeSeq, keepClose } = codesToStyle(codes);
    openCodes += openSeq;
    closeCodes = closeSeq + closeCodes;
    processedText = replaceCloseCode(processedText, closeSeq, openSeq, keepClose);
  }

  if (skipColorize) return text;

  return `${openCodes}${processedText}${closeCodes}`;
}

/** A constructor as `inherits` takes one (Node checks only that it is not null). */
interface InheritingConstructor {
  prototype: object | null;
}

/**
 * Inherit the prototype methods from one constructor into another.
 *
 * The Function.prototype.inherits from lang.js rewritten as a standalone
 * function (not on Function.prototype). NOTE: If this file is to be loaded
 * during bootstrapping this function needs to be rewritten using some native
 * functions as prototype setup using normal JavaScript does not work as
 * expected during bootstrapping (see mirror.js in r114903).
 * @param ctor Constructor function which needs to inherit the
 *   prototype.
 * @param superCtor Constructor function to inherit prototype from.
 * @throws {TypeError} Will error if either constructor is null, or if
 * the super constructor lacks a prototype.
 */
function inherits(ctor: InheritingConstructor, superCtor: InheritingConstructor): void {

  if (ctor === undefined || ctor === null)
    throw new ERR_INVALID_ARG_TYPE('ctor', 'Function', ctor);

  if (superCtor === undefined || superCtor === null)
    throw new ERR_INVALID_ARG_TYPE('superCtor', 'Function', superCtor);

  if (superCtor.prototype === undefined) {
    throw new ERR_INVALID_ARG_TYPE('superCtor.prototype',
                                   'Object', superCtor.prototype);
  }
  ObjectDefineProperty(ctor, 'super_', {
    __proto__: null,
    value: superCtor,
    writable: true,
    configurable: true,
  });
  ObjectSetPrototypeOf(ctor.prototype, superCtor.prototype);
}

/**
 * @deprecated since v6.0.0
 */
function _extend<T extends object>(target: T, source: unknown): T {
  // Don't do anything if source isn't an object
  if (source === null || typeof source !== 'object') return target;

  const keys = ObjectKeys(source);
  let i = keys.length;
  while (i--) {
    // Vela: Node's `target[keys[i]] = source[keys[i]]`.
    ReflectSet(target, keys[i], ReflectGet(source, keys[i]));
  }
  return target;
}

/** The callback a callbackified function takes last: Node's error-first callback. */
type Callback = (err: unknown, value?: unknown) => unknown;

const callbackifyOnRejected = (reason: unknown, cb: Callback): unknown => {
  // `!reason` guard inspired by bluebird (Ref: https://goo.gl/t5IS6M).
  // Because `null` is a special error value in callbacks which means "no error
  // occurred", we error-wrap so the callback consumer can distinguish between
  // "the promise rejected with null" or "the promise fulfilled with undefined".
  if (!reason) {
    const error = new ERR_FALSY_VALUE_REJECTION.HideStackFramesError(reason);
    ErrorCaptureStackTrace(error, callbackifyOnRejected);
    reason = error;
  }
  return cb(reason);
};

/** A function `callbackify` takes: one returning a promise. */
type PromiseReturning = (...args: never[]) => PromiseLike<unknown>;

/**
 * Converts a Promise-returning function to callback style
 */
function callbackify(original: PromiseReturning): (...args: unknown[]) => void {
  validateFunction(original, 'original');

  // We DO NOT return the promise as it gives the user a false sense that
  // the promise is actually somehow related to the callback's execution
  // and that the callback throwing will reject the promise.
  function callbackified(this: unknown, ...args: unknown[]): void {
    const maybeCb = ArrayPrototypePop(args);
    validateFunction(maybeCb, 'last argument');
    const cb: Callback = FunctionPrototypeBind(maybeCb, this);
    // In true node style we process the callback on `nextTick` with all the
    // implications (stack, `uncaughtException`, `async_hooks`)
    const promise: PromiseLike<unknown> = ReflectApply(original, this, args);
    promise
      .then((ret) => process.nextTick(cb, null, ret),
            (rej) => process.nextTick(callbackifyOnRejected, rej, cb));
  }

  const descriptors = ObjectGetOwnPropertyDescriptors(original);
  // It is possible to manipulate a functions `length` or `name` property. This
  // guards against the manipulation.
  if (typeof descriptors.length.value === 'number') {
    descriptors.length.value++;
  }
  if (typeof descriptors.name.value === 'string') {
    descriptors.name.value += 'Callbackified';
  }
  const propertiesValues = ObjectValues(descriptors);
  for (let i = 0; i < propertiesValues.length; i++) {
  // We want to use null-prototype objects to not rely on globally mutable
  // %Object.prototype%.
    ObjectSetPrototypeOf(propertiesValues[i], null);
  }
  ObjectDefineProperties(callbackified, descriptors);
  return callbackified;
}

/**
 * @param err
 */
function getSystemErrorMessage(err: number): string {
  validateNumber(err, 'err');
  if (err >= 0 || !NumberIsSafeInteger(err)) {
    throw new ERR_OUT_OF_RANGE('err', 'a negative integer', err);
  }
  return internalErrorMessage(err);
}

/**
 * @param err
 */
function getSystemErrorName(err: number): string {
  validateNumber(err, 'err');
  if (err >= 0 || !NumberIsSafeInteger(err)) {
    throw new ERR_OUT_OF_RANGE('err', 'a negative integer', err);
  }
  return internalErrorName(err);
}

function _errnoException(...args: ConstructorParameters<typeof ErrnoException>): ErrnoException {
  if (isErrorStackTraceLimitWritable()) {
    const limit = Error.stackTraceLimit;
    Error.stackTraceLimit = 0;
    const e = new ErrnoException(...args);
    Error.stackTraceLimit = limit;
    ErrorCaptureStackTrace(e, _errnoException);
    return e;
  }
  return new ErrnoException(...args);
}

function _exceptionWithHostPort(...args: ConstructorParameters<typeof ExceptionWithHostPort>): ExceptionWithHostPort {
  if (isErrorStackTraceLimitWritable()) {
    const limit = Error.stackTraceLimit;
    Error.stackTraceLimit = 0;
    const e = new ExceptionWithHostPort(...args);
    Error.stackTraceLimit = limit;
    ErrorCaptureStackTrace(e, _exceptionWithHostPort);
    return e;
  }
  return new ExceptionWithHostPort(...args);
}

/**
 * Parses the content of a `.env` file.
 * @param content
 */
function parseEnv(content: string): Record<string, string> {
  validateString(content, 'content');
  const pairs = hostParseEnv(content);
  const parsed = ObjectCreate(null) as Record<string, string>;
  for (let i = 0; i < pairs.length; i += 2) parsed[pairs[i]] = pairs[i + 1];
  return parsed;
}

const lazySourceMap = getLazy(() => require('node:internal/source_map/source_map_cache') as SourceMapCache);

/** A call site with its position mapped back through a source map. */
interface MappedCallSite {
  __proto__: null;
  functionName: string;
  scriptName: string;
  lineNumber: number;
  column: number;
  columnNumber: number;
}

/**
 * @param callSite The call site object to reconstruct from source map
 * @returns The reconstructed call site object
 */
function reconstructCallSite(callSite: CallSite): MappedCallSite | undefined {
  const { scriptName, lineNumber, columnNumber } = callSite;
  const sourceMap = lazySourceMap().findSourceMap(scriptName);
  if (!sourceMap) return;
  const entry = sourceMap.findEntry(lineNumber - 1, columnNumber - 1);
  if (!entry?.originalSource) return;
  return {
    __proto__: null,
    functionName: entry.name || callSite.functionName,
    scriptName: entry.originalSource,
    lineNumber: entry.originalLine + 1,
    column: entry.originalColumn + 1,
    columnNumber: entry.originalColumn + 1,
  };
}

/**
 *
 * The call site array to map
 * @param callSites
 *   Array of objects with the reconstructed call site
 */
function mapCallSite(callSites: CallSite[]): (CallSite | MappedCallSite)[] {
  const result: (CallSite | MappedCallSite)[] = [];
  for (let i = 0; i < callSites.length; ++i) {
    const callSite = callSites[i];
    const found = reconstructCallSite(callSite);
    ArrayPrototypePush(result, found ?? callSite);
  }
  return result;
}

/** `getCallSites`'s options. */
export interface CallSiteOptions {
  /** Map the positions through source maps. */
  sourceMap?: boolean;
}

/**
 * Returns the callSite
 * @param frameCount
 * @param options
 */
function getCallSites(frameCount: number | CallSiteOptions = 10, options?: CallSiteOptions): (CallSite | MappedCallSite)[] {
  // If options is not provided check if frameCount is an object
  if (options === undefined) {
    if (typeof frameCount === 'object') {
      // If frameCount is an object, it is the options object
      options = frameCount;
      validateObject(options, 'options');
      if (options.sourceMap !== undefined) {
        validateBoolean(options.sourceMap, 'options.sourceMap');
      }
      frameCount = 10;
    } else {
      // If options is not provided, set it to an empty object
      options = {};
    };
  } else {
    // If options is provided, validate it
    validateObject(options, 'options');
    if (options.sourceMap !== undefined) {
      validateBoolean(options.sourceMap, 'options.sourceMap');
    }
  }

  // Using kDefaultMaxCallStackSizeToCapture as reference
  validateInteger(frameCount, 'frameCount', 1, 200);
  // If options.sourceMaps is true or if sourceMaps are enabled but the option.sourceMaps is not set explicitly to false
  if (options.sourceMap === true || (getOptionValue('--enable-source-maps') && options.sourceMap !== false)) {
    return mapCallSite(bindingGetCallSites(frameCount));
  }
  return bindingGetCallSites(frameCount);
};

/** `util.deprecate`'s options. */
export interface DeprecateOptions {
  /** Whether the wrapper takes `fn`'s prototype and `length` (default true). */
  modifyPrototype?: boolean;
}

// Public util.deprecate API
function deprecate<F extends (...args: never[]) => unknown>(
  fn: F,
  msg: string,
  code?: string,
  { modifyPrototype }: DeprecateOptions = kEmptyObject,
): (...args: Parameters<F>) => ReturnType<F> {
  // An omitted option is `undefined`, which would not take `deprecate`'s default `true`.
  return internalDeprecate(fn, msg, code, undefined, modifyPrototype !== false);
}

function markPromiseAsHandled(promise: unknown): void {
  if (!isPromise(promise)) {
    throw new ERR_INVALID_ARG_TYPE('promise', 'Promise', promise);
  }
  bindingMarkPromiseAsHandled(promise);
}

// Keep the `exports =` so that various functions can still be monkeypatched
const util = {
  _errnoException,
  _exceptionWithHostPort,
  _extend: internalDeprecate(_extend,
                             'The `util._extend` API is deprecated. Please use Object.assign() instead.',
                             'DEP0060'),
  callbackify,
  convertProcessSignalToExitCode,
  debug: debuglog,
  debuglog,
  deprecate,
  format,
  styleText,
  formatWithOptions,
  getCallSites,
  getSystemErrorMap,
  getSystemErrorName,
  getSystemErrorMessage,
  inherits,
  inspect,
  isArray: internalDeprecate(ArrayIsArray,
                             'The `util.isArray` API is deprecated. Please use `Array.isArray()` instead.',
                             'DEP0044'),
  isDeepStrictEqual(a: unknown, b: unknown, skipPrototype?: boolean): boolean {
    if (internalDeepEqual === undefined) {
      internalDeepEqual = require('node:internal/util/comparisons').isDeepStrictEqual;
    }
    return internalDeepEqual(a, b, skipPrototype);
  },
  isPartialDeepStrictEqual(a: unknown, b: unknown): boolean {
    if (internalPartialDeepEqual === undefined) {
      internalPartialDeepEqual = require('node:internal/util/comparisons').isPartialStrictEqual;
    }
    return internalPartialDeepEqual(a, b);
  },
  markPromiseAsHandled,
  promisify,
  stripVTControlCharacters,
  toUSVString(input: unknown): string {
    return StringPrototypeToWellFormed(`${input}`);
  },
  get transferableAbortSignal(): Function {
    return lazyAbortController().transferableAbortSignal;
  },
  get transferableAbortController(): Function {
    return lazyAbortController().transferableAbortController;
  },
  get aborted(): Function {
    return lazyAbortController().aborted;
  },
  types,
  parseEnv,
};

// Vela: Node's `internalBinding('util').defineLazyProperties(target, id, keys)`, written
// in JavaScript (as Node had it before it moved to C++); the module comes from `load`,
// as a built-in can only `require` a name written out.
function defineLazyProperties(
  target: object,
  load: () => LazyModule,
  keys: readonly string[],
  enumerable = true,
): void {
  // Vela: Node's `{ __proto__: null }`, the same null-prototype object.
  const descriptors: PropertyDescriptorMap = ObjectCreate(null);
  let mod: LazyModule | undefined;
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    let lazyLoadedValue: unknown;
    function set(value: unknown): void {
      ObjectDefineProperty(target, key, {
        __proto__: null,
        writable: true,
        value,
      });
    }
    ObjectDefineProperty(set, 'name', {
      __proto__: null,
      value: `set ${key}`,
    });
    function get(): unknown {
      mod ??= load();
      if (lazyLoadedValue === undefined) {
        lazyLoadedValue = mod[key];
        set(lazyLoadedValue);
      }
      return lazyLoadedValue;
    }
    ObjectDefineProperty(get, 'name', {
      __proto__: null,
      value: `get ${key}`,
    });
    descriptors[key] = {
      __proto__: null,
      configurable: true,
      enumerable,
      get,
      set,
    };
  }
  ObjectDefineProperties(target, descriptors);
}

defineLazyProperties(
  util,
  () => require('node:internal/util/parse_args/parse_args') as LazyModule,
  ['parseArgs'],
);

defineLazyProperties(
  util,
  () => require('node:internal/encoding') as LazyModule,
  ['TextDecoder', 'TextEncoder'],
);

defineLazyProperties(
  util,
  () => require('node:internal/mime') as LazyModule,
  ['MIMEType', 'MIMEParams'],
);

defineLazyProperties(
  util,
  () => require('node:internal/util/diff') as LazyModule,
  ['diff'],
);

ObjectDefineProperties(util, {
  debounce: {
    __proto__: null,
    configurable: true,
    enumerable: true,
    get() { return (require('node:internal/util/debounce') as FunctionModule).default; },
  },
  throttle: {
    __proto__: null,
    configurable: true,
    enumerable: true,
    get() { return (require('node:internal/util/throttle') as FunctionModule).default; },
  },
});

defineLazyProperties(
  util,
  () => require('node:internal/util/trace_sigint') as LazyModule,
  ['setTraceSigInt'],
);

// Vela: Node's ES module facade for a built-in, written out: `module.exports` as the
// default and `"module.exports"` export, and its members by name. The members Node loads
// lazily (`MIMEType`, `diff`, `aborted`...) are exports of `internal/facade/util`, which
// an ES module gets when it asks for one, so loading this module loads none of theirs.
export default util;
export { util as 'module.exports' };
export {
  _errnoException,
  _exceptionWithHostPort,
  callbackify,
  convertProcessSignalToExitCode,
  debuglog,
  debuglog as debug,
  deprecate,
  format,
  styleText,
  formatWithOptions,
  getCallSites,
  getSystemErrorMap,
  getSystemErrorName,
  getSystemErrorMessage,
  inherits,
  inspect,
  markPromiseAsHandled,
  promisify,
  stripVTControlCharacters,
  types,
  parseEnv,
};
export { TextDecoder, TextEncoder } from 'node:internal/encoding';
export { parseArgs } from 'node:internal/util/parse_args/parse_args';
const { _extend: deprecatedExtend } = util;
export { deprecatedExtend as _extend };
export const {
  isArray,
  isDeepStrictEqual,
  isPartialDeepStrictEqual,
  toUSVString,
} = util;
