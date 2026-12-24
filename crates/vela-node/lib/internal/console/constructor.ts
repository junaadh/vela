// Ported from Node.js v26.12.1, lib/internal/console/constructor.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and host functions where Node calls
// into C++ (`previewEntries`). Left out: the snapshot half of `initializeGlobalConsole`, as
// Vela builds no startup snapshots.

// The Console constructor is not actually used to construct the global
// console. It's exported for backwards compatibility.

const {
  ArrayFrom,
  ArrayIsArray,
  ArrayPrototypeForEach,
  ArrayPrototypePush,
  ArrayPrototypeUnshift,
  Boolean,
  ErrorCaptureStackTrace,
  FunctionPrototypeBind,
  MapPrototypeGet,
  MapPrototypeValues,
  ObjectAssign,
  ObjectCreate,
  ObjectDefineProperties,
  ObjectDefineProperty,
  ObjectKeys,
  ObjectPrototypeHasOwnProperty,
  ObjectValues,
  ReflectApply,
  ReflectConstruct,
  ReflectGet,
  RegExpPrototypeSymbolReplace,
  SafeArrayIterator,
  SafeMap,
  SafeWeakMap,
  StringPrototypeIncludes,
  StringPrototypeRepeat,
  StringPrototypeSlice,
  SymbolHasInstance,
  SymbolToStringTag,
  TypeError,
} = primordials;

import { trace, nodeTraceEventCategory, kTraceCount } from 'node:internal/trace_events';
import { writeConsoleDirectly } from 'node:internal/process/stdio';
import { codes, isStackOverflowError } from 'node:internal/errors';
import {
  validateArray,
  validateInteger,
  validateObject,
  validateOneOf,
} from 'node:internal/validators';
const { previewEntries } = internalBinding('util');
import { Buffer } from 'node:buffer';
import { assignFunctionName } from 'node:internal/util';
import {
  inspect,
  formatWithOptions,
  type InspectOptions,
} from 'node:internal/util/inspect';
import {
  isTypedArray, isSet, isMap, isSetIterator, isMapIterator,
} from 'node:internal/util/types';
import { time, timeLog, timeEnd, kNone, type TimesStore } from 'node:internal/util/debuglog';
import { channel } from 'node:diagnostics_channel';

const {
  ERR_CONSOLE_WRITABLE_STREAM,
  ERR_INCOMPATIBLE_OPTION_PAIR,
} = codes;
const { isBuffer } = Buffer;

// Vela: the keys below are made with the global `Symbol`, not the primordial, as only a
// call to the global gives each a `unique symbol` type, which the Console interface needs
// to declare the properties they key. The module runs while Node's bootstrap does, before
// any program could replace the global.
const kCounts = Symbol('counts');

const onLog = channel('console.log');
const onWarn = channel('console.warn');
const onError = channel('console.error');
const onInfo = channel('console.info');
const onDebug = channel('console.debug');

const kTraceConsoleCategory = nodeTraceEventCategory('node.console');

const kMaxGroupIndentation = 1000;

/** `node:internal/cli_table`, which `table` loads the first time it is called. */
type CliTableModule = typeof import('node:internal/cli_table');
/** `node:internal/util/colors`, loaded the first time colors are decided. */
type UtilColorsModule = typeof import('node:internal/util/colors');
/** `node:internal/readline/callbacks`, which `clear` loads. */
type ReadlineCallbacksModule = typeof import('node:internal/readline/callbacks');

// Lazy loaded for startup performance.
let cliTable: CliTableModule['default'] | undefined;

let utilColors: UtilColorsModule['default'] | undefined;
function lazyUtilColors(): UtilColorsModule['default'] {
  utilColors ??= (require('node:internal/util/colors') as UtilColorsModule).default;
  return utilColors;
}

// Track amount of indentation required via `console.group()`.
const kGroupIndentationWidth = Symbol('kGroupIndentWidth');
const kFormatForStderr = Symbol('kFormatForStderr');
const kFormatForStdout = Symbol('kFormatForStdout');
const kGetInspectOptions = Symbol('kGetInspectOptions');
const kColorMode = Symbol('kColorMode');
const kIsConsole = Symbol('kIsConsole');
const kWriteToConsole = Symbol('kWriteToConsole');
const kBindProperties = Symbol('kBindProperties');
const kBindStreamsEager = Symbol('kBindStreamsEager');
const kBindStreamsLazy = Symbol('kBindStreamsLazy');
// Vela: the global console's way past the stream of a file (`internal/process/stdio`).
const kWriteDirectly = Symbol('kWriteDirectly');
const kUseStdout = Symbol('kUseStdout');
const kUseStderr = Symbol('kUseStderr');
const kGroupIndentationString = Symbol('kGroupIndentationString');

/** What a console writes to: a writable stream (`process.stdout` and `process.stderr`). */
export type ConsoleStream = VelaWriteStream;

/** Which of its two streams a console writes a line to. */
type ConsoleStreamChoice = typeof kUseStdout | typeof kUseStderr;

/** `colorMode`: colors always, never, or when the stream takes them. */
export type ColorMode = boolean | 'auto';

/** The callback a console gives `stream.write`, to keep a failed write from throwing. */
export type WriteErrorHandler = (error?: Error | null) => void;

/** Where the global console finds its streams, the first time it writes (`process`). */
export interface ConsoleStreamSource {
  readonly stdout: ConsoleStream;
  readonly stderr: ConsoleStream;
}

/** `new Console(options)`. */
export interface ConsoleConstructorOptions {
  /** Required: the constructor throws ERR_CONSOLE_WRITABLE_STREAM without it. */
  stdout?: ConsoleStream;
  stderr?: ConsoleStream;
  ignoreErrors?: boolean;
  colorMode?: ColorMode;
  inspectOptions?: InspectOptions | Map<ConsoleStream, InspectOptions>;
  groupIndentation?: number;
  /**
   * Never a function: the constructor takes an object whose `write` is a function for
   * `stdout` itself (`new Console(stdout, stderr, ignoreErrors)`).
   */
  write?: undefined;
}

/** The methods constructor.js writes out; `dirxml` and `groupCollapsed` are two of them again. */
export interface ConsoleMethodDefinitions {
  log(...data: unknown[]): void;
  info(...data: unknown[]): void;
  debug(...data: unknown[]): void;
  warn(...data: unknown[]): void;
  error(...data: unknown[]): void;
  dir(item?: unknown, options?: InspectOptions): void;
  time(label?: string): void;
  timeEnd(label?: string): void;
  timeLog(label?: string, ...data: unknown[]): void;
  trace(...data: unknown[]): void;
  assert(value: unknown, ...data: unknown[]): void;
  clear(): void;
  count(label?: string): void;
  countReset(label?: string): void;
  group(...data: unknown[]): void;
  groupEnd(): void;
  table(tabularData: unknown, properties?: readonly string[]): void;
}

/** The console API: what `console` and every Console have, as methods of their own. */
export interface ConsoleMethods extends ConsoleMethodDefinitions {
  dirxml(...data: unknown[]): void;
  groupCollapsed(...data: unknown[]): void;
}

/** The object `trace` captures a stack on: Node's error-like object, without a class. */
interface TraceRecord {
  name: string;
  message: string;
  stack?: string;
}

/**
 * A Console: the console API with its methods bound to it, and the state
 * `kBindStreamsEager`/`kBindStreamsLazy` and `kBindProperties` give it. The internal
 * methods live on `Console.prototype` (and on the global console itself).
 */
export interface Console extends ConsoleMethods {
  _stdout: ConsoleStream;
  _stderr: ConsoleStream;
  _stdoutErrorHandler: WriteErrorHandler;
  _stderrErrorHandler: WriteErrorHandler;
  _ignoreErrors: boolean;
  _times: TimesStore;
  // Corresponds to https://console.spec.whatwg.org/#count-map
  [kCounts]: Map<string, number>;
  [kColorMode]: ColorMode;
  [kIsConsole]: boolean;
  [kGroupIndentationWidth]: number;
  [kGroupIndentationString]: string;
  [kBindStreamsEager](stdout: ConsoleStream, stderr: ConsoleStream): void;
  [kBindStreamsLazy](object: ConsoleStreamSource): void;
  [kWriteDirectly]?: (useStdout: boolean, text: string) => boolean;
  [kBindProperties](ignoreErrors: unknown, colorMode: ColorMode, groupIndentation?: number): void;
  [kWriteToConsole](streamSymbol: ConsoleStreamChoice, string: string): boolean | undefined;
  [kGetInspectOptions](stream: ConsoleStream): InspectOptions;
  [kFormatForStdout](args: unknown[]): string;
  [kFormatForStderr](args: unknown[]): string;
  /** Whatever else a program puts on a console; the constructor binds every method. */
  [key: string]: unknown;
}

/** What `Console[Symbol.hasInstance]` reads of a value. */
interface ConsoleBrand {
  readonly [kIsConsole]?: boolean;
}

/** `Console`: callable with or without `new`. */
export interface ConsoleConstructor {
  new (options: ConsoleConstructorOptions): Console;
  new (stdout: ConsoleStream, stderr?: ConsoleStream, ignoreErrors?: boolean): Console;
  (options: ConsoleConstructorOptions): Console;
  (stdout: ConsoleStream, stderr?: ConsoleStream, ignoreErrors?: boolean): Console;
  readonly prototype: Console;
}

// Node tells `new Console(stdout, stderr, ignoreErrors)` from `new Console(options)` by
// whether the first argument's `write` is a function.
function isStdoutArgument(options: ConsoleConstructorOptions | ConsoleStream): options is ConsoleStream {
  return typeof options.write === 'function';
}

const optionsMap = new SafeWeakMap<Console, Map<ConsoleStream, InspectOptions>>();
// Vela: TypeScript has no declaration for a function that is both callable and
// constructible; `ConsoleConstructor` says what this one is.
const Console = function Console(
  this: Console,
  options?: ConsoleConstructorOptions | ConsoleStream, /* or: stdout, stderr, ignoreErrors = true */
): Console | undefined {
  // We have to test new.target here to see if this function is called
  // with new, because we need to define a custom instanceof to accommodate
  // the global console.
  if (new.target === undefined) {
    return ReflectConstruct(Console, arguments);
  }

  if (!options || isStdoutArgument(options)) {
    options = {
      stdout: options,
      stderr: arguments[1],
      ignoreErrors: arguments[2],
    };
  }

  const {
    stdout,
    stderr = stdout,
    ignoreErrors = true,
    colorMode = 'auto',
    inspectOptions,
    groupIndentation,
  } = options;

  if (!stdout || typeof stdout.write !== 'function') {
    throw new ERR_CONSOLE_WRITABLE_STREAM('stdout');
  }
  if (!stderr || typeof stderr.write !== 'function') {
    throw new ERR_CONSOLE_WRITABLE_STREAM('stderr');
  }

  validateOneOf(colorMode, 'colorMode', ['auto', true, false]);

  if (groupIndentation !== undefined) {
    validateInteger(groupIndentation, 'groupIndentation',
                    0, kMaxGroupIndentation);
  }

  if (inspectOptions !== undefined) {
    validateObject(inspectOptions, 'options.inspectOptions');

    const inspectOptionsMap: Map<ConsoleStream, InspectOptions> = isMap(inspectOptions) ?
      inspectOptions : new SafeMap([
        [stdout, inspectOptions],
        [stderr, inspectOptions],
      ]);

    for (const inspectOptions of MapPrototypeValues(inspectOptionsMap)) {
      if (inspectOptions.colors !== undefined &&
          options.colorMode !== undefined) {
        throw new ERR_INCOMPATIBLE_OPTION_PAIR(
          'options.inspectOptions.color', 'colorMode');
      }
    }
    optionsMap.set(this, inspectOptionsMap);
  }

  // Bind the prototype functions to this Console instance
  ArrayPrototypeForEach(ObjectKeys(Console.prototype), (key) => {
    // We have to bind the methods grabbed from the instance instead of from
    // the prototype so that users extending the Console can override them
    // from the prototype chain of the subclass.
    const method = this[key];
    // Vela: Node binds whatever is there; binding a value that is not a function throws
    // this TypeError.
    if (typeof method !== 'function') {
      throw new TypeError('Bind must be called on a function');
    }
    this[key] = FunctionPrototypeBind(method, this);
    ObjectDefineProperty(this[key], 'name', {
      __proto__: null,
      value: key,
    });
  });

  this[kBindStreamsEager](stdout, stderr);
  this[kBindProperties](ignoreErrors, colorMode, groupIndentation);
} as ConsoleConstructor;

const consolePropAttributes = {
  writable: true,
  enumerable: false,
  configurable: true,
};

// Fixup global.console instanceof global.console.Console
ObjectDefineProperty(Console, SymbolHasInstance, {
  __proto__: null,
  value: assignFunctionName(SymbolHasInstance, function(instance: ConsoleBrand): boolean | undefined {
    return instance[kIsConsole];
  }),
});

const kColorInspectOptions: InspectOptions = { colors: true };
const kNoColorInspectOptions: InspectOptions = {};

ObjectDefineProperties(Console.prototype, {
  [kBindStreamsEager]: {
    __proto__: null,
    ...consolePropAttributes,
    // Eager version for the Console constructor
    value: assignFunctionName(kBindStreamsEager, function(this: Console, stdout: ConsoleStream, stderr: ConsoleStream): void {
      ObjectDefineProperties(this, {
        '_stdout': { __proto__: null, ...consolePropAttributes, value: stdout },
        '_stderr': { __proto__: null, ...consolePropAttributes, value: stderr },
      });
    }),
  },
  [kBindStreamsLazy]: {
    __proto__: null,
    ...consolePropAttributes,
    // Lazily load the stdout and stderr from an object so we don't
    // create the stdio streams when they are not even accessed
    value: assignFunctionName(kBindStreamsLazy, function(this: Console, object: ConsoleStreamSource): void {
      let stdout: ConsoleStream | undefined;
      let stderr: ConsoleStream | undefined;
      ObjectDefineProperties(this, {
        '_stdout': {
          __proto__: null,
          enumerable: false,
          configurable: true,
          get(): ConsoleStream {
            return stdout ||= object.stdout;
          },
          set(value: ConsoleStream): void { stdout = value; },
        },
        '_stderr': {
          __proto__: null,
          enumerable: false,
          configurable: true,
          get(): ConsoleStream {
            return stderr ||= object.stderr;
          },
          set(value: ConsoleStream): void { stderr = value; },
        },
        [kWriteDirectly]: {
          __proto__: null,
          ...consolePropAttributes,
          value: object !== process ? undefined : (useStdout: boolean, text: string): boolean =>
            writeConsoleDirectly(useStdout, useStdout ? stdout : stderr, text),
        },
      });
    }),
  },
  [kBindProperties]: {
    __proto__: null,
    ...consolePropAttributes,
    value: assignFunctionName(kBindProperties, function(
      this: Console,
      ignoreErrors: unknown,
      colorMode: ColorMode,
      groupIndentation: number = 2,
    ): void {
      ObjectDefineProperties(this, {
        '_stdoutErrorHandler': {
          __proto__: null,
          ...consolePropAttributes,
          value: createWriteErrorHandler(this, kUseStdout),
        },
        '_stderrErrorHandler': {
          ...consolePropAttributes,
          __proto__: null,
          value: createWriteErrorHandler(this, kUseStderr),
        },
        '_ignoreErrors': {
          __proto__: null,
          ...consolePropAttributes,
          value: Boolean(ignoreErrors),
        },
        '_times': { __proto__: null, ...consolePropAttributes, value: new SafeMap() },
        // Corresponds to https://console.spec.whatwg.org/#count-map
        [kCounts]: { __proto__: null, ...consolePropAttributes, value: new SafeMap() },
        [kColorMode]: { __proto__: null, ...consolePropAttributes, value: colorMode },
        [kIsConsole]: { __proto__: null, ...consolePropAttributes, value: true },
        [kGroupIndentationWidth]: {
          __proto__: null,
          ...consolePropAttributes,
          value: groupIndentation,
        },
        [kGroupIndentationString]: {
          __proto__: null,
          ...consolePropAttributes,
          value: '',
        },
        [SymbolToStringTag]: {
          __proto__: null,
          writable: false,
          enumerable: false,
          configurable: true,
          value: 'console',
        },
      });
    }),
  },
  [kWriteToConsole]: {
    __proto__: null,
    ...consolePropAttributes,
    value: assignFunctionName(kWriteToConsole, function(
      this: Console,
      streamSymbol: ConsoleStreamChoice,
      string: string,
    ): boolean | undefined {
      const ignoreErrors = this._ignoreErrors;
      const groupIndent = this[kGroupIndentationString];

      const useStdout = streamSymbol === kUseStdout;

      if (groupIndent.length !== 0) {
        if (StringPrototypeIncludes(string, '\n')) {
          string = RegExpPrototypeSymbolReplace(/\n/g, string, `\n${groupIndent}`);
        }
        string = groupIndent + string;
      }
      string += '\n';

      // Vela: before the stream is asked for, which would make it.
      const direct = this[kWriteDirectly];
      if (direct !== undefined && direct(useStdout, string)) return;

      const stream = useStdout ? this._stdout : this._stderr;
      const errorHandler = useStdout ?
        this._stdoutErrorHandler : this._stderrErrorHandler;

      if (ignoreErrors === false) return stream.write(string);

      // There may be an error occurring synchronously (e.g. for files or TTYs
      // on POSIX systems) or asynchronously (e.g. pipes on POSIX systems), so
      // handle both situations.
      try {
        // Add and later remove a noop error handler to catch synchronous
        // errors.
        if (stream.listenerCount('error') === 0)
          stream.once('error', noop);

        stream.write(string, errorHandler);
      } catch (e) {
        // Console is a debugging utility, so it swallowing errors is not
        // desirable even in edge cases such as low stack space.
        if (isStackOverflowError(e))
          throw e;
        // Sorry, there's no proper way to pass along the error here.
      } finally {
        stream.removeListener('error', noop);
      }
    }),
  },
  [kGetInspectOptions]: {
    __proto__: null,
    ...consolePropAttributes,
    value: assignFunctionName(kGetInspectOptions, function(this: Console, stream: ConsoleStream): InspectOptions {
      let color: ColorMode | undefined = this[kColorMode];
      if (color === 'auto') {
        color = lazyUtilColors().shouldColorize(stream);
      }

      const inspectOptionsMap = optionsMap.get(this);
      const options = inspectOptionsMap ? MapPrototypeGet(inspectOptionsMap, stream) : undefined;
      if (options) {
        if (options.colors === undefined) {
          options.colors = color;
        }
        return options;
      }

      return color ? kColorInspectOptions : kNoColorInspectOptions;
    }),
  },
  [kFormatForStdout]: {
    __proto__: null,
    ...consolePropAttributes,
    value: assignFunctionName(kFormatForStdout, function(this: Console, args: unknown[]): string {
      if (args.length === 1) {
        // Fast path: single string, don't call format.
        // Avoids ReflectApply and validation overhead.
        const a0 = args[0];
        if (typeof a0 === 'string') {
          return a0;
        }
      }
      const opts = this[kGetInspectOptions](this._stdout);
      ArrayPrototypeUnshift(args, opts);
      return ReflectApply(formatWithOptions, null, args);
    }),
  },
  [kFormatForStderr]: {
    __proto__: null,
    ...consolePropAttributes,
    value: assignFunctionName(kFormatForStderr, function(this: Console, args: unknown[]): string {
      if (args.length === 1) {
        // Fast path: single string, don't call format.
        // Avoids ReflectApply and validation overhead.
        const a0 = args[0];
        if (typeof a0 === 'string') {
          return a0;
        }
      }
      const opts = this[kGetInspectOptions](this._stderr);
      ArrayPrototypeUnshift(args, opts);
      return ReflectApply(formatWithOptions, null, args);
    }),
  },
});

// Make a function that can serve as the callback passed to `stream.write()`.
function createWriteErrorHandler(instance: Console, streamSymbol: ConsoleStreamChoice): WriteErrorHandler {
  return (err) => {
    // This conditional evaluates to true if and only if there was an error
    // that was not already emitted (which happens when the _write callback
    // is invoked asynchronously).
    const stream = streamSymbol === kUseStdout ?
      instance._stdout : instance._stderr;
    if (err !== null && !stream._writableState.errorEmitted) {
      // If there was an error, it will be emitted on `stream` as
      // an `error` event. Adding a `once` listener will keep that error
      // from becoming an uncaught exception, but since the handler is
      // removed after the event, non-console.* writes won't be affected.
      // we are only adding noop if there is no one else listening for 'error'
      if (stream.listenerCount('error') === 0) {
        stream.once('error', noop);
      }
    }
  };
}

function timeLogImpl(consoleRef: Console, label: string, formatted: string, args?: unknown[]): void {
  if (args === undefined) {
    consoleRef.log('%s: %s', label, formatted);
  } else {
    consoleRef.log('%s: %s', label, formatted, ...new SafeArrayIterator(args));
  }
}

const consoleMethods: ConsoleMethodDefinitions = {
  log(this: Console, ...args: unknown[]): void {
    if (onLog.hasSubscribers) {
      onLog.publish(args);
    }
    this[kWriteToConsole](kUseStdout, this[kFormatForStdout](args));
  },

  info(this: Console, ...args: unknown[]): void {
    if (onInfo.hasSubscribers) {
      onInfo.publish(args);
    }
    this[kWriteToConsole](kUseStdout, this[kFormatForStdout](args));
  },

  debug(this: Console, ...args: unknown[]): void {
    if (onDebug.hasSubscribers) {
      onDebug.publish(args);
    }
    this[kWriteToConsole](kUseStdout, this[kFormatForStdout](args));
  },

  warn(this: Console, ...args: unknown[]): void {
    if (onWarn.hasSubscribers) {
      onWarn.publish(args);
    }
    this[kWriteToConsole](kUseStderr, this[kFormatForStderr](args));
  },

  error(this: Console, ...args: unknown[]): void {
    if (onError.hasSubscribers) {
      onError.publish(args);
    }
    this[kWriteToConsole](kUseStderr, this[kFormatForStderr](args));
  },

  dir(this: Console, object?: unknown, options?: InspectOptions): void {
    this[kWriteToConsole](kUseStdout, inspect(object, {
      customInspect: false,
      ...this[kGetInspectOptions](this._stdout),
      ...options,
    }));
  },

  time(this: Console, label: string = 'default'): void {
    time(this._times, kTraceConsoleCategory, 'console.time()', kNone, label, `time::${label}`);
  },

  timeEnd(this: Console, label: string = 'default'): void {
    timeEnd(this._times, kTraceConsoleCategory, 'console.timeEnd()', kNone, (label, formatted, args) => timeLogImpl(this, label, formatted, args), label, `time::${label}`);
  },

  timeLog(this: Console, label: string = 'default', ...data: unknown[]): void {
    timeLog(this._times, kTraceConsoleCategory, 'console.timeLog()', kNone, (label, formatted, args) => timeLogImpl(this, label, formatted, args), label, `time::${label}`, data);
  },

  trace: function trace(this: Console, ...args: unknown[]): void {
    const err: TraceRecord = {
      name: 'Trace',
      message: this[kFormatForStderr](args),
    };
    ErrorCaptureStackTrace(err, trace);
    this.error(err.stack);
  },

  // Defined by: https://console.spec.whatwg.org/#assert
  assert(this: Console, expression: unknown, ...args: unknown[]): void {
    if (!expression) {
      if (args.length && typeof args[0] === 'string') {
        args[0] = `Assertion failed: ${args[0]}`;
      } else {
        ArrayPrototypeUnshift(args, 'Assertion failed');
      }
      // The arguments will be formatted in warn() again
      ReflectApply(this.warn, this, args);
    }
  },

  // Defined by: https://console.spec.whatwg.org/#clear
  clear(this: Console): void {
    // It only makes sense to clear if _stdout is a TTY.
    // Otherwise, do nothing.
    if (this._stdout.isTTY && process.env.TERM !== 'dumb') {
      // The require is here intentionally to avoid readline being
      // required too early when console is first loaded.
      const {
        cursorTo,
        clearScreenDown,
      } = require('node:internal/readline/callbacks') as ReadlineCallbacksModule;
      cursorTo(this._stdout, 0, 0);
      clearScreenDown(this._stdout);
    }
  },

  // Defined by: https://console.spec.whatwg.org/#count
  count(this: Console, label: string = 'default'): void {
    // Ensures that label is a string, and only things that can be
    // coerced to strings. e.g. Symbol is not allowed
    label = `${label}`;
    const counts = this[kCounts];
    let count = counts.get(label);
    if (count === undefined)
      count = 1;
    else
      count++;
    counts.set(label, count);
    trace(kTraceCount, kTraceConsoleCategory, `count::${label}`, 0, count);
    this.log(`${label}: ${count}`);
  },

  // Defined by: https://console.spec.whatwg.org/#countreset
  countReset(this: Console, label: string = 'default'): void {
    const counts = this[kCounts];
    if (!counts.has(label)) {
      process.emitWarning(`Count for '${label}' does not exist`);
      return;
    }
    trace(kTraceCount, kTraceConsoleCategory, `count::${label}`, 0, 0);
    counts.delete(`${label}`);
  },

  group(this: Console, ...data: unknown[]): void {
    if (data.length > 0) {
      ReflectApply(this.log, this, data);
    }

    let currentIndentation = this[kGroupIndentationString];
    currentIndentation += StringPrototypeRepeat(' ', this[kGroupIndentationWidth]);
    this[kGroupIndentationString] = currentIndentation;
  },

  groupEnd(this: Console): void {
    const currentIndentation = this[kGroupIndentationString];
    const newIndentation = StringPrototypeSlice(
      currentIndentation,
      0,
      currentIndentation.length - this[kGroupIndentationWidth],
    );

    this[kGroupIndentationString] = newIndentation;
  },

  // https://console.spec.whatwg.org/#table
  table(this: Console, tabularData: unknown, properties?: readonly string[]): void {
    if (properties !== undefined)
      validateArray(properties, 'properties');

    if (tabularData === null || typeof tabularData !== 'object')
      return this.log(tabularData);

    // Vela: the loaded table function is also kept in a local, which TypeScript knows is set.
    const table = cliTable ??= (require('node:internal/cli_table') as CliTableModule).default;
    const final = (k: string[], v: string[][]): void => this.log(table(k, v));

    const _inspect = (v: unknown): string => {
      const depth = v !== null &&
                    typeof v === 'object' &&
                    !isArray(v) &&
                    ObjectKeys(v).length > 2 ? -1 : 0;
      const opt: InspectOptions = {
        depth,
        maxArrayLength: 3,
        breakLength: Infinity,
        ...this[kGetInspectOptions](this._stdout),
      };
      return inspect(v, opt);
    };
    const getIndexArray = (length: number): string[] => ArrayFrom(
      { length }, (_, i) => _inspect(i));

    // Vela: Node puts the preview of an iterator back in `tabularData`; here it has a
    // variable of its own, and `tabularData` stays the object the table was asked for.
    const mapIter = isMapIterator(tabularData);
    let isKeyValue = false;
    let i = 0;
    let preview: unknown[] | undefined;
    if (mapIter) {
      const res = previewEntries(tabularData, true);
      preview = res[0];
      isKeyValue = res[1];
    }

    if (isKeyValue || (preview === undefined && isMap(tabularData))) {
      const keys: string[] = [];
      const values: string[] = [];
      let length = 0;
      if (preview !== undefined) {
        for (; i < preview.length / 2; ++i) {
          ArrayPrototypePush(keys, _inspect(preview[i * 2]));
          ArrayPrototypePush(values, _inspect(preview[i * 2 + 1]));
          length++;
        }
      } else if (isMap(tabularData)) {
        for (const { 0: k, 1: v } of tabularData) {
          ArrayPrototypePush(keys, _inspect(k));
          ArrayPrototypePush(values, _inspect(v));
          length++;
        }
      }
      return final([
        iterKey, keyKey, valuesKey,
      ], [
        getIndexArray(length),
        keys,
        values,
      ]);
    }

    const setIter = isSetIterator(tabularData);
    if (setIter)
      preview = previewEntries(tabularData);

    const setlike = preview ?? (isSet(tabularData) ? tabularData : undefined);
    if (setlike !== undefined) {
      const values: string[] = [];
      let length = 0;
      for (const v of setlike) {
        ArrayPrototypePush(values, _inspect(v));
        length++;
      }
      return final([iterKey, valuesKey], [getIndexArray(length), values]);
    }

    // Vela: Node writes `{ __proto__: null }`; ObjectCreate(null) is the same object, typed as
    // the columns by key it becomes.
    const map: Record<string, string[]> = ObjectCreate(null);
    let hasPrimitives = false;
    const valuesKeyArray: string[] = [];
    const indexKeyArray = ObjectKeys(tabularData);

    for (; i < indexKeyArray.length; i++) {
      const item: unknown = ReflectGet(tabularData, indexKeyArray[i]);
      // Vela: Node's one loop over the keys, split by whether the item is a primitive.
      if (item === null || (typeof item !== 'function' && typeof item !== 'object')) {
        if (properties === undefined) {
          hasPrimitives = true;
          valuesKeyArray[i] = _inspect(item);
        } else {
          for (const key of properties) {
            map[key] ??= [];
            map[key][i] = '';
          }
        }
      } else {
        const keys = properties || ObjectKeys(item);
        for (const key of keys) {
          map[key] ??= [];
          if (!ObjectPrototypeHasOwnProperty(item, key))
            map[key][i] = '';
          else
            map[key][i] = _inspect(ReflectGet(item, key));
        }
      }
    }

    const keys = ObjectKeys(map);
    const values = ObjectValues(map);
    if (hasPrimitives) {
      ArrayPrototypePush(keys, valuesKey);
      ArrayPrototypePush(values, valuesKeyArray);
    }
    ArrayPrototypeUnshift(keys, indexKey);
    ArrayPrototypeUnshift(values, indexKeyArray);

    return final(keys, values);
  },
};

const keyKey = 'Key';
const valuesKey = 'Values';
const indexKey = '(index)';
const iterKey = '(iteration index)';

const isArray = (v: unknown): boolean => ArrayIsArray(v) || isTypedArray(v) || isBuffer(v);

function noop(): void {}

// Vela: Node's loop over ReflectOwnKeys(consoleMethods) setting each on the prototype is
// what ObjectAssign does (every key of the literal is its own and enumerable).
ObjectAssign(Console.prototype, consoleMethods);

Console.prototype.dirxml = Console.prototype.log;
Console.prototype.groupCollapsed = Console.prototype.group;

function initializeGlobalConsole(globalConsole: Console): void {
  globalConsole[kBindStreamsLazy](process);
  // Vela: Node goes on to keep the inspector's console methods out of a startup
  // snapshot; Vela builds none.
}

export {
  Console,
  kBindStreamsLazy,
  kBindProperties,
  initializeGlobalConsole,
};
