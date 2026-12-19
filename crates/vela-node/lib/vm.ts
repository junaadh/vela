// Ported from Node.js v26.12.1, lib/vm.js (MIT: see crates/vela-node/LICENSE).

import { codes } from 'node:internal/errors';
import {
  validateArray,
  validateBoolean,
  validateInt32,
  validateObject,
  validateString,
  validateUint32,
} from 'node:internal/validators';

const {
  ArrayIsArray,
  ArrayPrototypeJoin,
  Function,
  ObjectCreate,
  ObjectDefineProperty,
  ObjectFreeze,
  ObjectGetOwnPropertyNames,
  ObjectKeys,
  PromiseResolve,
  SafeWeakSet,
  StringPrototypeTrim,
  Symbol,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
} = codes;

const contexts = new SafeWeakSet<object>();

export const constants = ObjectFreeze({
  USE_MAIN_CONTEXT_DEFAULT_LOADER: Symbol('vm_dynamic_import_default_internal'),
  DONT_CONTEXTIFY: Symbol('vm_context_no_contextify'),
});

export interface ContextOptions {
  name?: string;
  origin?: string;
  codeGeneration?: { strings?: boolean; wasm?: boolean };
  microtaskMode?: 'afterEvaluate';
}

export interface RunningScriptOptions {
  filename?: string;
  lineOffset?: number;
  columnOffset?: number;
  displayErrors?: boolean;
  timeout?: number;
  breakOnSigint?: boolean;
  microtaskMode?: 'afterEvaluate';
}

export interface ScriptOptions {
  filename?: string;
  lineOffset?: number;
  columnOffset?: number;
  cachedData?: ArrayBufferView;
  produceCachedData?: boolean;
  importModuleDynamically?: unknown;
}

function validateScriptOptions(options?: ScriptOptions | RunningScriptOptions | string): RunningScriptOptions {
  if (options === undefined) return {};
  if (typeof options === 'string') return { filename: options };
  validateObject(options, 'options');
  if (options.filename !== undefined) validateString(options.filename, 'options.filename');
  if (options.lineOffset !== undefined) validateInt32(options.lineOffset, 'options.lineOffset');
  if (options.columnOffset !== undefined) validateInt32(options.columnOffset, 'options.columnOffset');
  if ('timeout' in options && options.timeout !== undefined) {
    validateUint32(options.timeout, 'options.timeout');
  }
  if ('displayErrors' in options && options.displayErrors !== undefined) {
    validateBoolean(options.displayErrors, 'options.displayErrors');
  }
  if ('breakOnSigint' in options && options.breakOnSigint !== undefined) {
    validateBoolean(options.breakOnSigint, 'options.breakOnSigint');
  }
  return options;
}

export function isContext(sandbox: unknown): boolean {
  if (typeof sandbox !== 'object' || sandbox === null) {
    throw new ERR_INVALID_ARG_TYPE('object', 'Object', sandbox);
  }
  return contexts.has(sandbox);
}

export function createContext(
  contextObject: Record<string, unknown> | symbol = {},
  options?: ContextOptions,
): Record<string, unknown> {
  if (options !== undefined) {
    validateObject(options, 'options');
    if (options.name !== undefined) validateString(options.name, 'options.name');
    if (options.origin !== undefined) validateString(options.origin, 'options.origin');
  }
  if (contextObject === constants.DONT_CONTEXTIFY) {
    const fresh: Record<string, unknown> = {};
    contexts.add(fresh);
    return fresh;
  }
  if (typeof contextObject !== 'object' || contextObject === null) {
    throw new ERR_INVALID_ARG_TYPE('contextObject', 'Object', contextObject);
  }
  contexts.add(contextObject);
  return contextObject;
}

const VALID_IDENT = /^[A-Za-z_$][A-Za-z0-9_$]*$/;
const RESERVED = new Set([
  'break', 'case', 'catch', 'class', 'const', 'continue', 'debugger', 'default',
  'delete', 'do', 'else', 'enum', 'export', 'extends', 'false', 'finally', 'for',
  'function', 'if', 'import', 'in', 'instanceof', 'new', 'null', 'return', 'super',
  'switch', 'this', 'throw', 'true', 'try', 'typeof', 'var', 'void', 'while', 'with',
  'yield', 'let', 'static', 'await', 'implements', 'interface', 'package', 'private',
  'protected', 'public', 'globalThis', 'global', 'self', 'arguments', 'eval',
]);

function evalInObject(code: string, ctx: Record<string, unknown>): unknown {
  // Execute code with `globalThis`/`global`/`self` bound to `ctx`, `this === ctx`,
  // and valid-identifier properties of `ctx` in scope (without `with`, which is disallowed
  // in strict mode).
  if (StringPrototypeTrim(code).length === 0) return undefined;
  // Global bindings include non-enumerable names. Object.keys would also
  // invoke the sandbox's descriptor trap for every name.
  const allKeys = ObjectGetOwnPropertyNames(ctx);
  const paramNames: string[] = ['globalThis', 'global', 'self'];
  const paramVals: unknown[] = [ctx, ctx, ctx];
  for (let i = 0; i < allKeys.length; i++) {
    const k = allKeys[i];
    if (VALID_IDENT.test(k) && !RESERVED.has(k)) {
      paramNames.push(k);
      paramVals.push(ctx[k]);
    }
  }
  let runner: (...args: unknown[]) => unknown;
  try {
    // Try as expression first so `vm.runInNewContext('1 + 2', ctx)` returns completion value.
    runner = new Function(...paramNames, `return (\n${code}\n);`) as (...args: unknown[]) => unknown;
  } catch {
    runner = new Function(...paramNames, code) as (...args: unknown[]) => unknown;
  }
  const before = new Set(ObjectKeys(globalThis));
  const result = runner.apply(ctx, paramVals);
  const after = ObjectKeys(globalThis);
  for (let i = 0; i < after.length; i++) {
    const k = after[i];
    if (!before.has(k) && !(k in ctx)) {
      ctx[k] = (globalThis as Record<string, unknown>)[k];
      delete (globalThis as Record<string, unknown>)[k];
    }
  }
  return result;
}

export class Script {
  #code: string;
  cachedDataRejected = false;
  cachedDataProduced = false;

  constructor(code: string, options?: ScriptOptions | string) {
    const str = `${code}`;
    validateScriptOptions(options);
    // Validate syntax eagerly (like V8's Script constructor)
    new Function(str);
    this.#code = str;
  }

  runInThisContext(options?: RunningScriptOptions | string): unknown {
    validateScriptOptions(options);
    // Indirect eval runs in global scope and returns completion value
    const indirectEval = eval;
    return indirectEval(this.#code);
  }

  runInContext(contextifiedObject: Record<string, unknown>, options?: RunningScriptOptions | string): unknown {
    if (!isContext(contextifiedObject)) {
      throw new ERR_INVALID_ARG_TYPE('contextifiedObject', 'vm.Context', contextifiedObject);
    }
    validateScriptOptions(options);
    return evalInObject(this.#code, contextifiedObject);
  }

  runInNewContext(
    contextObject?: Record<string, unknown> | symbol,
    options?: RunningScriptOptions | string,
  ): unknown {
    const ctx = createContext(contextObject ?? {});
    return this.runInContext(ctx, options);
  }

  createCachedData(): Buffer {
    return Buffer.alloc(0);
  }
}

export function runInThisContext(code: string, options?: RunningScriptOptions | string): unknown {
  return new Script(code, options).runInThisContext(options);
}

export function runInContext(
  code: string,
  contextifiedObject: Record<string, unknown>,
  options?: RunningScriptOptions | string,
): unknown {
  return new Script(code, options).runInContext(contextifiedObject, options);
}

export function runInNewContext(
  code: string,
  contextObject?: Record<string, unknown> | symbol,
  options?: RunningScriptOptions | string,
): unknown {
  return new Script(code, options).runInNewContext(contextObject, options);
}

export interface CompileFunctionOptions {
  filename?: string;
  lineOffset?: number;
  columnOffset?: number;
  cachedData?: ArrayBufferView;
  produceCachedData?: boolean;
  parsingContext?: Record<string, unknown>;
  contextExtensions?: Record<string, unknown>[];
}

export function compileFunction(
  code: string,
  params: string[] = [],
  options: CompileFunctionOptions = {},
): (...args: unknown[]) => unknown {
  validateString(code, 'code');
  if (params !== undefined) {
    validateArray(params, 'params');
    for (let i = 0; i < params.length; i++) {
      validateString(params[i], `params[${i}]`);
    }
  }
  validateObject(options, 'options');
  if (options.parsingContext !== undefined && !isContext(options.parsingContext)) {
    throw new ERR_INVALID_ARG_TYPE('options.parsingContext', 'vm.Context', options.parsingContext);
  }
  if (options.contextExtensions !== undefined) {
    validateArray(options.contextExtensions, 'options.contextExtensions');
  }

  const paramList = ArrayPrototypeJoin(params, ', ');
  const ctx = options.parsingContext;
  const exts = options.contextExtensions;

  let fn: (...args: unknown[]) => unknown;
  if (ctx || (exts && exts.length > 0)) {
    const merged: Record<string, unknown> = ObjectCreate(null);
    if (ctx) {
      const ks = ObjectKeys(ctx);
      for (let i = 0; i < ks.length; i++) {
        ObjectDefineProperty(merged, ks[i], {
          enumerable: true,
          configurable: true,
          get: () => ctx[ks[i]],
          set: (v: unknown) => { ctx[ks[i]] = v; },
        });
      }
    }
    if (exts) {
      for (let e = 0; e < exts.length; e++) {
        const ext = exts[e];
        const ks = ObjectKeys(ext);
        for (let i = 0; i < ks.length; i++) {
          ObjectDefineProperty(merged, ks[i], {
            enumerable: true,
            configurable: true,
            get: () => ext[ks[i]],
            set: (v: unknown) => { ext[ks[i]] = v; },
          });
        }
      }
    }
    const factory = new Function(
      '__vela_scope__',
      `with (__vela_scope__) { return function(${paramList}) {\n${code}\n}; }`,
    );
    fn = factory(merged) as (...args: unknown[]) => unknown;
  } else {
    fn = new Function(...params, code) as (...args: unknown[]) => unknown;
  }

  return fn;
}

export function measureMemory(_options?: { mode?: string; execution?: string }): Promise<{ total: { jsMemoryEstimate: number; jsMemoryRange: [number, number] } }> {
  return PromiseResolve({
    total: {
      jsMemoryEstimate: 0,
      jsMemoryRange: [0, 0],
    },
  });
}

const vmExports = {
  Script,
  createContext,
  isContext,
  runInContext,
  runInNewContext,
  runInThisContext,
  compileFunction,
  measureMemory,
  constants,
};

export { vmExports as 'module.exports' };
export default vmExports;
