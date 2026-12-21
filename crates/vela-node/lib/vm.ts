// Ported from Node.js v26.12.1, lib/vm.js (MIT: see crates/vela-node/LICENSE).

import { codes } from 'node:internal/errors';
import { Parser } from 'node:internal/deps/acorn/acorn/dist/acorn';
import { createHook } from 'node:internal/promise_hooks';
import {
  validateArray,
  validateBoolean,
  validateBuffer,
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
  ObjectGetOwnPropertyDescriptor,
  ObjectKeys,
  PromiseResolve,
  SafeWeakMap,
  SafeWeakSet,
  StringPrototypeTrim,
  Symbol,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
} = codes;

const contexts = new SafeWeakSet<object>();
// Contexts made with `microtaskMode: 'afterEvaluate'`.
const ownQueues = new SafeWeakSet<object>();
/** Contexts made with `DONT_CONTEXTIFY`: ordinary globals, with no interceptor. */
const uncontextified = new SafeWeakSet<object>();
const { asyncDepth, leaveAsync, runMicrotasks } = internalBinding('vela_loop');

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
  contextName?: string;
  contextOrigin?: string;
  contextCodeGeneration?: { strings?: boolean; wasm?: boolean };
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
    validateUint32(options.timeout, 'options.timeout', true);
  }
  if ('displayErrors' in options && options.displayErrors !== undefined) {
    validateBoolean(options.displayErrors, 'options.displayErrors');
  }
  if ('breakOnSigint' in options && options.breakOnSigint !== undefined) {
    validateBoolean(options.breakOnSigint, 'options.breakOnSigint');
  }
  if ('contextName' in options && options.contextName !== undefined) {
    validateString(options.contextName, 'options.contextName');
  }
  if ('contextOrigin' in options && options.contextOrigin !== undefined) {
    validateString(options.contextOrigin, 'options.contextOrigin');
  }
  if ('contextCodeGeneration' in options && options.contextCodeGeneration !== undefined) {
    validateObject(options.contextCodeGeneration, 'options.contextCodeGeneration');
    const generated = options.contextCodeGeneration;
    if (generated.strings !== undefined) {
      validateBoolean(generated.strings, 'options.contextCodeGeneration.strings');
    }
    if (generated.wasm !== undefined) {
      validateBoolean(generated.wasm, 'options.contextCodeGeneration.wasm');
    }
  }
  if ('produceCachedData' in options && options.produceCachedData !== undefined) {
    validateBoolean(options.produceCachedData, 'options.produceCachedData');
  }
  if ('cachedData' in options && options.cachedData !== undefined) {
    validateBuffer(options.cachedData, 'options.cachedData');
  }
  return options;
}

// A stand-in for V8's code cache: the source itself, so a later compile of the
// same text is accepted and any other buffer is rejected.
const CACHE_PREFIX = 'vela-vm-cache\n';

function encodeCachedData(source: string): Buffer {
  return Buffer.from(CACHE_PREFIX + source, 'utf8');
}

function cachedDataMatches(data: ArrayBufferView, source: string): boolean {
  const bytes = Buffer.from(data.buffer, data.byteOffset, data.byteLength);
  return bytes.equals(encodeCachedData(source));
}

function scriptFilename(filename: string | undefined): string {
  return filename !== undefined && filename.length > 0 ? filename : '<anonymous>';
}

// `new Function` wraps the body two lines down and names the file `<eval>.js`.
// Node's compileFunction reports the body at `filename:line:column`, with the
// offsets applied to that body position.
function isIdentCharCode(ch: string): boolean {
  return (ch >= 'a' && ch <= 'z') || (ch >= 'A' && ch <= 'Z') || (ch >= '0' && ch <= '9') || ch === '_' || ch === '$';
}

// V8 reports a compiled function's ReferenceError at the keyword that reads the
// name (`return`, `throw`, `void`, `typeof`) when that keyword comes first.
// Vela reports the identifier, so move the column back to that keyword.
function referenceErrorColumn(code: string, line: number, column: number): number {
  const text = code.split('\n')[line - 1] ?? '';
  let i = column - 1;
  if (i < 0 || i > text.length) return column;
  while (i > 0 && isIdentCharCode(text[i - 1])) i -= 1;
  let j = i;
  while (j > 0 && (text[j - 1] === ' ' || text[j - 1] === '\t')) j -= 1;
  let k = j;
  while (k > 0 && isIdentCharCode(text[k - 1])) k -= 1;
  const word = text.slice(k, j);
  if (word === 'return' || word === 'throw' || word === 'void' || word === 'typeof' || word === 'await' || word === 'delete') {
    return k + 1;
  }
  return column;
}

function rewriteCompiledStack(
  err: Error,
  filename: string,
  lineOffset: number,
  columnOffset: number,
  code: string,
): void {
  const stack = err.stack;
  if (typeof stack !== 'string') return;
  const lines = stack.split('\n');
  for (let i = 1; i < lines.length; i++) {
    const raw = lines[i];
    if (!raw.startsWith('    at ') || !raw.includes('<eval>.js')) continue;
    const text = raw.slice(7);
    const open = text.lastIndexOf(' (');
    const loc = open >= 0 && text.endsWith(')') ? text.slice(open + 2, -1) : text;
    const lastColon = loc.lastIndexOf(':');
    const prevColon = lastColon > 0 ? loc.lastIndexOf(':', lastColon - 1) : -1;
    if (prevColon < 0) continue;
    const line = Number(loc.slice(prevColon + 1, lastColon));
    const column = Number(loc.slice(lastColon + 1));
    if (!Number.isFinite(line) || !Number.isFinite(column)) continue;
    const bodyLine = line - 2;
    if (bodyLine < 1) continue;
    const adjusted = err.name === 'ReferenceError' ? referenceErrorColumn(code, bodyLine, column) : column;
    const shownColumn = bodyLine === 1 ? adjusted + columnOffset : adjusted;
    lines[i] = `    at ${filename}:${bodyLine + lineOffset}:${shownColumn}`;
  }
  err.stack = lines.join('\n');
}

const VANILLA_BUILTINS = [
  'Object', 'Function', 'Array', 'Number', 'parseFloat', 'parseInt', 'Infinity',
  'NaN', 'undefined', 'Boolean', 'String', 'Symbol', 'Date', 'Promise', 'RegExp',
  'Error', 'AggregateError', 'EvalError', 'RangeError', 'ReferenceError',
  'SyntaxError', 'TypeError', 'URIError', 'globalThis', 'JSON', 'Math', 'Intl',
  'ArrayBuffer', 'Atomics', 'Uint8Array', 'Int8Array', 'Uint16Array', 'Int16Array',
  'Uint32Array', 'Int32Array', 'BigUint64Array', 'BigInt64Array',
  'Uint8ClampedArray', 'Float32Array', 'Float64Array', 'Float16Array', 'DataView',
  'Map', 'BigInt', 'Set', 'Iterator', 'WeakMap', 'WeakSet', 'Proxy', 'Reflect',
  'FinalizationRegistry', 'WeakRef', 'decodeURI', 'decodeURIComponent', 'encodeURI',
  'encodeURIComponent', 'escape', 'unescape', 'eval', 'isFinite', 'isNaN', 'console',
  'Temporal', 'SuppressedError', 'DisposableStack', 'AsyncDisposableStack',
  'SharedArrayBuffer', 'WebAssembly',
];

/**
 * Gives a new uncontextified global the built-ins as own, non-enumerable properties, in
 * V8's order: `Object.getOwnPropertyNames` lists them and `Object.keys` does not.
 * `globalThis` is the global itself. Names Vela does not have yet are left out.
 */
function defineVanillaBuiltins(global: Record<string, unknown>): void {
  for (const name of VANILLA_BUILTINS) {
    const value = name === 'globalThis' ? global : (globalThis as Record<string, unknown>)[name];
    if (value === undefined && name !== 'undefined') continue;
    const fixed = name === 'undefined' || name === 'NaN' || name === 'Infinity';
    ObjectDefineProperty(global, name, {
      __proto__: null,
      configurable: !fixed,
      enumerable: false,
      writable: !fixed,
      value,
    });
  }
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
    if (options.codeGeneration !== undefined) {
      validateObject(options.codeGeneration, 'options.codeGeneration');
    }
  }
  if (contextObject === constants.DONT_CONTEXTIFY) {
    const fresh: Record<string, unknown> = {};
    // Node's uncontextified global still has the built-ins, as non-enumerable
    // properties, so `context.Array` is a function and `Object.keys(context)` is empty.
    defineVanillaBuiltins(fresh);
    contexts.add(fresh);
    uncontextified.add(fresh);
    if (options?.microtaskMode === 'afterEvaluate') ownQueues.add(fresh);
    applyCodeGeneration(fresh, options);
    return fresh;
  }
  if (typeof contextObject !== 'object' || contextObject === null) {
    throw new ERR_INVALID_ARG_TYPE('contextObject', 'Object', contextObject);
  }
  contexts.add(contextObject);
  if (options?.microtaskMode === 'afterEvaluate') ownQueues.add(contextObject);
  // The sandbox stays the object `createContext` returns. `this` inside the
  // context is a proxy, which is what Node's contextified global is.
  if (typeof contextifyHook === 'function') contextifyHook(contextObject);
  applyCodeGeneration(contextObject, options);
  return contextObject;
}

// Captured at load. After a sandbox is active, `globalThis` names that sandbox.
const contextifyHook = (globalThis as Record<string, unknown>).__velaContextify as
  | ((ctx: object) => void)
  | undefined;
const vmEnterHook = (globalThis as Record<string, unknown>).__velaVmEnter as
  | ((ctx: Record<string, unknown>) => void)
  | undefined;
const vmLeaveHook = (globalThis as Record<string, unknown>).__velaVmLeave as (() => void) | undefined;
const currentRealmHook = (globalThis as Record<string, unknown>).__velaCurrentRealm as
  | (() => unknown)
  | undefined;

// Promise continuations created inside a vm context must see that context again.
// The script itself leaves the context when it returns, including when it returns
// a promise, so the continuation re-enters from the promise hooks.
const activeVmContexts: Record<string, unknown>[] = [];
const promiseVmContext = new SafeWeakMap<object, Record<string, unknown>>();
let vmPromiseHooks = false;

function ensureVmPromiseHooks(): void {
  if (vmPromiseHooks) return;
  vmPromiseHooks = true;
  createHook({
    init(promise: object): void {
      const ctx = currentRealm();
      if (ctx !== undefined) promiseVmContext.set(promise, ctx);
    },
    before(promise: object): void {
      const ctx = promiseVmContext.get(promise);
      if (ctx !== undefined) vmEnter(ctx);
    },
    after(promise: object): void {
      if (promiseVmContext.has(promise)) vmLeave();
    },
  });
}

function currentRealm(): Record<string, unknown> | undefined {
  if (typeof currentRealmHook !== 'function') return undefined;
  const ctx = currentRealmHook();
  if (ctx === undefined || ctx === null || typeof ctx !== 'object') return undefined;
  return ctx as Record<string, unknown>;
}

function vmEnter(ctx: Record<string, unknown>): void {
  ensureVmPromiseHooks();
  activeVmContexts.push(ctx);
  if (typeof vmEnterHook === 'function') {
    vmEnterHook(ctx);
  }
}

function vmLeave(): void {
  activeVmContexts.pop();
  if (typeof vmLeaveHook === 'function') {
    vmLeaveHook();
  }
}

// A callback scheduled while a context is active must run in that context.
// The test passes the outer `setTimeout` into the sandbox, so the timer itself
// is what has to re-enter.
// Named, as Node's `processImmediate` and `listOnTimeout` are: the REPL cuts a stack
// at the last frame without a name, which must be the user's callback.
internalBinding('vela_loop').setVmContextHooks(
  () => currentRealm(),
  function runInScheduledContext(ctx: unknown, fn: () => void): void {
    vmEnter(ctx as Record<string, unknown>);
    try {
      fn();
    } finally {
      vmLeave();
    }
  },
);

const evalScriptHook = (globalThis as Record<string, unknown>).__velaEvalScript as
  | typeof import('vela:eval').evalScript
  | undefined;
const scriptHasLexical = (globalThis as Record<string, unknown>).__velaScriptHasLexical as
  | ((ctx: object, name: string) => boolean)
  | undefined;
const scriptHasVar = (globalThis as Record<string, unknown>).__velaScriptHasVar as
  | ((ctx: object, name: string) => boolean)
  | undefined;
const setScriptStrict = (globalThis as Record<string, unknown>).__velaSetScriptStrict as
  | ((on: boolean) => void)
  | undefined;
const setContextCodeGeneration = (globalThis as Record<string, unknown>).__velaSetContextCodeGeneration as
  | ((ctx: object, strings: boolean, wasm: boolean) => void)
  | undefined;

function contextOptionsFromRun(options?: RunningScriptOptions): ContextOptions | undefined {
  if (options === undefined) return undefined;
  if (
    options.contextName === undefined &&
    options.contextOrigin === undefined &&
    options.contextCodeGeneration === undefined &&
    options.microtaskMode === undefined
  ) {
    return undefined;
  }
  return {
    name: options.contextName,
    origin: options.contextOrigin,
    codeGeneration: options.contextCodeGeneration,
    microtaskMode: options.microtaskMode,
  };
}

function applyCodeGeneration(ctx: object, options?: ContextOptions): void {
  let strings = true;
  let wasm = true;
  if (options?.codeGeneration !== undefined) {
    validateObject(options.codeGeneration, 'options.codeGeneration');
    const given = options.codeGeneration;
    if (given.strings !== undefined) {
      validateBoolean(given.strings, 'options.codeGeneration.strings');
      strings = given.strings;
    }
    if (given.wasm !== undefined) {
      validateBoolean(given.wasm, 'options.codeGeneration.wasm');
      wasm = given.wasm;
    }
  }
  if (typeof setContextCodeGeneration === 'function') {
    setContextCodeGeneration(ctx, strings, wasm);
  }
}

/** Whether `code` starts with a directive prologue that includes `"use strict"`. */
function hasUseStrictDirective(code: string): boolean {
  let index = 0;
  const skip = (): void => {
    while (index < code.length) {
      const ch = code[index];
      if (ch === ' ' || ch === '\t' || ch === '\n' || ch === '\r' || ch === '\f' || ch === '\v') {
        index++;
        continue;
      }
      if (ch === '/' && code[index + 1] === '/') {
        const end = code.indexOf('\n', index + 2);
        index = end < 0 ? code.length : end + 1;
        continue;
      }
      if (ch === '/' && code[index + 1] === '*') {
        const end = code.indexOf('*/', index + 2);
        index = end < 0 ? code.length : end + 2;
        continue;
      }
      break;
    }
  };
  while (index < code.length) {
    skip();
    const quote = code[index];
    if (quote !== '"' && quote !== "'") return false;
    const start = index + 1;
    index++;
    while (index < code.length && code[index] !== quote) {
      if (code[index] === '\\') return false;
      index++;
    }
    if (index >= code.length) return false;
    const text = code.slice(start, index);
    index++;
    skip();
    if (code[index] === ';') index++;
    else if (index < code.length && code[index] !== '\n' && code[index] !== '\r') return false;
    if (text === 'use strict') return true;
  }
  return false;
}

interface ScriptDecl {
  type?: string;
  kind?: string;
  id?: { name?: string } | null;
  declarations?: { id?: { type?: string; name?: string } }[];
  body?: ScriptDecl[];
  cases?: { consequent?: ScriptDecl[] }[];
  block?: { body?: ScriptDecl[] };
  handler?: { body?: { body?: ScriptDecl[] } } | null;
  finalizer?: { body?: ScriptDecl[] } | null;
  consequent?: ScriptDecl | ScriptDecl[];
  alternate?: ScriptDecl | null;
}

/** Legacy `RegExp.$1` .. `$9`. Acorn's own matches would otherwise replace them. */
function legacyCaptures(): string[] {
  const regexp = RegExp as RegExpConstructor & Record<string, string>;
  const saved = [''];
  for (let index = 1; index <= 9; index++) {
    const value = regexp[`$${index}`];
    saved.push(typeof value === 'string' ? value : '');
  }
  return saved;
}

/** Puts `saved` back with the same nine-group match Node's REPL uses. */
function restoreLegacyCaptures(saved: string[]): void {
  const sep = '\u0000\u0000\u0000';
  const matcher = new RegExp(
    `^${sep}(.*)${sep}(.*)${sep}(.*)${sep}(.*)${sep}(.*)${sep}(.*)${sep}(.*)${sep}(.*)${sep}(.*)$`,
  );
  matcher.exec(saved.join(sep));
}

/** Top-level `var`/`function` names and `let`/`const`/`class` names of a classic script. */
function scriptBindings(code: string): { vars: string[]; lexicals: string[] } {
  const vars: string[] = [];
  const lexicals: string[] = [];
  let body: ScriptDecl[];
  // The REPL restores `RegExp.$1` before `runInThisContext`. This parse runs after
  // that, and a match with no groups clears the captures the script is about to read.
  const saved = legacyCaptures();
  try {
    const parsed = Parser.parse(code, {
      ecmaVersion: 'latest',
      allowAwaitOutsideFunction: true,
      allowReturnOutsideFunction: true,
    }) as { body?: ScriptDecl[] };
    body = parsed.body ?? [];
  } catch {
    return { vars, lexicals };
  } finally {
    restoreLegacyCaptures(saved);
  }
  const addVar = (name: string | undefined): void => {
    if (name !== undefined && !vars.includes(name)) vars.push(name);
  };
  const walkVars = (nodes: ScriptDecl[] | undefined): void => {
    if (nodes === undefined) return;
    for (const node of nodes) {
      if (node.type === 'VariableDeclaration' && node.kind === 'var') {
        for (const decl of node.declarations ?? []) {
          if (decl.id?.type === 'Identifier') addVar(decl.id.name);
        }
      } else if (node.type === 'BlockStatement' || node.type === 'Program') {
        walkVars(node.body);
      } else if (node.type === 'IfStatement') {
        walkVars(Array.isArray(node.consequent) ? node.consequent : node.consequent === undefined ? undefined : [node.consequent]);
        if (node.alternate !== undefined && node.alternate !== null) walkVars([node.alternate]);
      } else if (node.type === 'SwitchStatement') {
        for (const arm of node.cases ?? []) walkVars(arm.consequent);
      } else if (node.type === 'TryStatement') {
        walkVars(node.block?.body);
        walkVars(node.handler?.body?.body);
        walkVars(node.finalizer?.body);
      } else if (Array.isArray(node.body) && node.type !== 'FunctionDeclaration' && node.type !== 'ClassDeclaration') {
        walkVars(node.body);
      } else if (node.type === 'LabeledStatement' || node.type === 'WhileStatement' || node.type === 'DoWhileStatement' || node.type === 'ForStatement' || node.type === 'ForOfStatement' || node.type === 'ForInStatement') {
        const inner = (node as ScriptDecl & { body?: ScriptDecl }).body;
        if (inner !== undefined) walkVars([inner]);
      }
    }
  };
  walkVars(body);
  for (const node of body) {
    if (node.type === 'FunctionDeclaration') addVar(node.id?.name);
    if (node.type === 'VariableDeclaration' && node.kind !== 'var') {
      for (const decl of node.declarations ?? []) {
        if (decl.id?.type === 'Identifier' && decl.id.name !== undefined) lexicals.push(decl.id.name);
      }
    }
    if (node.type === 'ClassDeclaration' && node.id?.name !== undefined) lexicals.push(node.id.name);
  }
  return { vars, lexicals };
}

/** The global's own names that are not configurable: `undefined`, `NaN`, `Infinity`. */
function isFixedBuiltin(name: string): boolean {
  return name === 'undefined' || name === 'NaN' || name === 'Infinity';
}

/** Whether `ctx` is an ordinary global: the main one or a `DONT_CONTEXTIFY` one. */
function isOrdinaryGlobal(ctx: Record<string, unknown>): boolean {
  return ctx === globalThis || uncontextified.has(ctx);
}

/**
 * A restricted global property: a non-configurable own property of the global. A
 * contextified sandbox stands behind V8's global, whose fixed built-ins count too.
 */
function isRestrictedGlobal(ctx: Record<string, unknown>, name: string): boolean {
  if (!isOrdinaryGlobal(ctx) && isFixedBuiltin(name)) return true;
  const descriptor = ObjectGetOwnPropertyDescriptor(ctx, name);
  return descriptor !== undefined && descriptor.configurable === false;
}

function checkScriptRedeclaration(code: string, ctx: Record<string, unknown>): void {
  if (typeof scriptHasLexical !== 'function' || typeof scriptHasVar !== 'function') return;
  const { vars, lexicals } = scriptBindings(code);
  for (const name of lexicals) {
    // As GlobalDeclarationInstantiation: an earlier script's declaration of the name,
    // or a restricted global property. V8 records var names only on an ordinary
    // global; a contextified sandbox's vars sit behind its interceptor and never conflict.
    if (
      scriptHasLexical(ctx, name) ||
      (isOrdinaryGlobal(ctx) && scriptHasVar(ctx, name)) ||
      isRestrictedGlobal(ctx, name)
    ) {
      throw new SyntaxError(`Identifier '${name}' has already been declared`);
    }
  }
  for (const name of vars) {
    if (scriptHasLexical(ctx, name)) {
      throw new SyntaxError(`Identifier '${name}' has already been declared`);
    }
  }
}

function isIdentChar(ch: string): boolean {
  return (ch >= 'a' && ch <= 'z') || (ch >= 'A' && ch <= 'Z') || (ch >= '0' && ch <= '9') || ch === '_' || ch === '$';
}

// Node vm scripts are sloppy, so a top-level `this` is the sandbox. Vela eval is
// strict and leaves `this` undefined. Rewrite only top-level `this`; a function's
// own `this` stays as written.
function rewriteTopLevelThis(code: string): string {
  let out = '';
  let i = 0;
  let depth = 0;
  while (i < code.length) {
    const ch = code[i];
    const next = i + 1 < code.length ? code[i + 1] : '';
    if (ch === '/' && next === '/') {
      const end = code.indexOf('\n', i);
      const stop = end < 0 ? code.length : end;
      out += code.slice(i, stop);
      i = stop;
      continue;
    }
    if (ch === '/' && next === '*') {
      const end = code.indexOf('*/', i + 2);
      const stop = end < 0 ? code.length : end + 2;
      out += code.slice(i, stop);
      i = stop;
      continue;
    }
    if (ch === '\'' || ch === '"' || ch === '`') {
      let j = i + 1;
      while (j < code.length) {
        if (code[j] === '\\') {
          j += 2;
          continue;
        }
        if (code[j] === ch) {
          j += 1;
          break;
        }
        j += 1;
      }
      out += code.slice(i, j);
      i = j;
      continue;
    }
    if (ch === '{') depth += 1;
    if (ch === '}' && depth > 0) depth -= 1;
    if (
      depth === 0 &&
      ch === 't' &&
      code.slice(i, i + 4) === 'this' &&
      (i === 0 || !isIdentChar(code[i - 1])) &&
      (i + 4 === code.length || !isIdentChar(code[i + 4]))
    ) {
      out += 'globalThis';
      i += 4;
      continue;
    }
    out += ch;
    i += 1;
  }
  return out;
}

/**
 * Node's syntax errors carry the source line and a caret above the stack.
 * The REPL prints that block even when `displayErrors` is false.
 */
export function attachSyntaxDecoration(
  err: Error,
  code: string,
  filename: string,
  line: number,
  column: number,
  endColumn: number,
): void {
  const symbols = internalBinding('util').privateSymbols;
  const marked = err as Error & { [key: symbol]: unknown };
  if (typeof marked[symbols.arrow_message_private_symbol] === 'string') return;
  const source = code.split('\n')[Math.max(0, line - 1)] ?? '';
  const start = Math.max(0, Math.min(column, source.length));
  const end = Math.max(start + 1, endColumn);
  const caret = `${' '.repeat(start)}${'^'.repeat(end - start)}`;
  marked[symbols.arrow_message_private_symbol] = `${filename}:${line}\n${source}\n${caret}\n\n`;
}

function rewriteVmStack(err: Error, filename: string | undefined, lineOffset: number, columnOffset: number): void {
  const stack = err.stack;
  if (typeof stack !== 'string' || filename === undefined) return;
  const lines = stack.split('\n');
  for (let i = 0; i < lines.length; i++) {
    const raw = lines[i];
    const at = raw.indexOf('at ');
    if (at < 0) continue;
    const text = raw.slice(at + 3);
    const open = text.lastIndexOf(' (');
    const loc = open >= 0 && text.endsWith(')') ? text.slice(open + 2, -1) : text;
    const lastColon = loc.lastIndexOf(':');
    const prevColon = lastColon > 0 ? loc.lastIndexOf(':', lastColon - 1) : -1;
    if (prevColon < 0) continue;
    const file = loc.slice(0, prevColon);
    if (file !== filename && !file.endsWith(`/${filename}`) && file !== '<eval>.js' && !file.endsWith('/<eval>.js')) continue;
    const line = Number(loc.slice(prevColon + 1, lastColon));
    const column = Number(loc.slice(lastColon + 1));
    if (!Number.isFinite(line) || !Number.isFinite(column)) continue;
    const shownColumn = line === 1 ? column + columnOffset : column;
    const shown = `${filename}:${line + lineOffset}:${shownColumn}`;
    lines[i] = open >= 0 ? `${raw.slice(0, at + 3)}${text.slice(0, open)} (${shown})` : `${raw.slice(0, at + 3)}${shown}`;
  }
  err.stack = lines.join('\n');
}

function stackPosition(stack: string, filename: string): { line: number; column: number } | undefined {
  for (const raw of stack.split('\n')) {
    const match = new RegExp(`${filename.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}:(\\d+):(\\d+)`).exec(raw);
    if (match !== null) return { line: Number(match[1]), column: Number(match[2]) };
  }
  return undefined;
}

/**
 * Node's runtime caret sits on the first character of the statement that threw,
 * not on the stack column. ` throw new Error()` therefore underlines `throw`.
 */
function statementCaret(code: string, line: number, column: number): number {
  const lines = code.split('\n');
  let index = 0;
  for (let i = 0; i < line - 1; i++) index += (lines[i]?.length ?? 0) + 1;
  index += Math.max(0, column - 1);
  const saved = legacyCaptures();
  try {
    const parsed = Parser.parse(code, {
      ecmaVersion: 'latest',
      allowAwaitOutsideFunction: true,
      allowReturnOutsideFunction: true,
    });
    let best: { start: number; end: number } | undefined;
    const walk = (node: unknown): void => {
      if (node === null || typeof node !== 'object') return;
      if (Array.isArray(node)) {
        for (const child of node) walk(child);
        return;
      }
      const item = node as { type?: string; start?: number; end?: number };
      if (
        typeof item.start === 'number' &&
        typeof item.end === 'number' &&
        item.start <= index &&
        index < item.end &&
        typeof item.type === 'string' &&
        (item.type.endsWith('Statement') || item.type.endsWith('Declaration'))
      ) {
        if (best === undefined || item.end - item.start < best.end - best.start) {
          best = { start: item.start, end: item.end };
        }
      }
      for (const value of Object.values(item)) walk(value);
    };
    walk(parsed);
    if (best !== undefined) {
      const lineStart = code.lastIndexOf('\n', best.start - 1) + 1;
      const startLine = code.slice(0, best.start).split('\n').length;
      if (startLine === line) return best.start - lineStart;
    }
  } catch {
    // The script already ran, so a parse failure here keeps the stack column.
  } finally {
    restoreLegacyCaptures(saved);
  }
  return Math.max(0, column - 1);
}

/** Line and column Vela puts in a syntax error message, or the start of the script. */
function syntaxPosition(err: Error): { line: number; column: number } {
  const match = /:(\d+):(\d+)\)?\s*$/.exec(err.message);
  if (match === null) return { line: 1, column: 0 };
  return { line: Number(match[1]), column: Math.max(0, Number(match[2]) - 1) };
}

/** Whether `err` says that a script was stopped, not what one threw: it names no line. */
function wasStopped(err: Error & { code?: unknown }): boolean {
  return err.code === 'ERR_SCRIPT_EXECUTION_TIMEOUT' || err.code === 'ERR_SCRIPT_EXECUTION_INTERRUPTED';
}

function evalInObject(
  code: string,
  ctx: Record<string, unknown>,
  options: RunningScriptOptions,
): unknown {
  const { filename, displayErrors = true, lineOffset = 0, columnOffset = 0, timeout, breakOnSigint } = options;
  // Free names resolve through the sandbox while it is the active vm context.
  // Eval keeps the script completion value. Top-level `this` is rewritten to
  // `globalThis`, which the sandbox lookup returns as the context.
  if (StringPrototypeTrim(code).length === 0) return undefined;
  if (typeof evalScriptHook !== 'function') {
    throw new ERR_INVALID_ARG_TYPE('code', 'string', code);
  }
  checkScriptRedeclaration(code, ctx);
  const source = rewriteTopLevelThis(code);
  const depth = activeVmContexts.length;
  const running = asyncDepth();
  vmEnter(ctx);
  if (typeof setScriptStrict === 'function') setScriptStrict(hasUseStrictDirective(code));
  let left = false;
  const leave = (): void => {
    if (!left) {
      left = true;
      if (typeof setScriptStrict === 'function') setScriptStrict(false);
      // More than this script's when it was stopped: no `finally` ran inside it.
      leaveAsync(running);
      while (activeVmContexts.length > depth) vmLeave();
    }
  };
  try {
    return evalScriptHook(source, filename, timeout, breakOnSigint, ownQueues.has(ctx) ? runMicrotasks : undefined);
  } catch (err) {
    // Leave before the exception reaches the uncaught handler, which reads `process`.
    leave();
    // Node's default `displayErrors` puts `filename:line` and the source line
    // above the stack. The REPL passes `displayErrors: false` and prints the
    // stack itself, so that prefix must stay off.
    // A compile error of this script names the script in the message. A
    // SyntaxError thrown while the script runs, including `eval()`, does not.
    if (
      err instanceof SyntaxError &&
      filename !== undefined &&
      err.message.includes(`(${filename}:`)
    ) {
      const pos = syntaxPosition(err);
      attachSyntaxDecoration(err, code, filename, pos.line + lineOffset, pos.column + (pos.line === 1 ? columnOffset : 0), pos.column + 1 + (pos.line === 1 ? columnOffset : 0));
    } else if (displayErrors && err instanceof Error && !wasStopped(err) && typeof err.stack === 'string') {
      // Not for the REPL: it filters the frames itself, and reading `stack` fixes its text.
      rewriteVmStack(err, filename, lineOffset, columnOffset);
      if (filename !== undefined) {
        const pos = stackPosition(err.stack, filename) ?? { line: 1 + lineOffset, column: columnOffset };
        const sourceLine = code.split('\n')[Math.max(0, pos.line - 1 - lineOffset)] ?? '';
        const sourceColumn = Math.max(1, pos.column - (pos.line === 1 + lineOffset ? columnOffset : 0));
        const caretAt = statementCaret(code, pos.line - lineOffset, sourceColumn);
        attachSyntaxDecoration(err, code, filename, pos.line, caretAt, caretAt + 1);
        if (!err.stack.startsWith(`${filename}:`)) {
          err.stack = `${filename}:${pos.line}\n${sourceLine}\n${' '.repeat(caretAt)}^\n\n${err.stack}`;
        }
      }
    }
    throw err;
  } finally {
    leave();
  }
}

// V8 records the last `//# sourceMappingURL=` or `//@ sourceMappingURL=` comment.
// A bare `// sourceMappingURL=` is not that comment.
function sourceMapURLOf(code: string): string | undefined {
  let found: string | undefined;
  for (const line of code.split('\n')) {
    const match = /(?:\/\/[#@]|\/\*)[ \t]*sourceMappingURL=([^\s*]+)/.exec(line);
    if (match) found = match[1];
  }
  return found;
}

export class Script {
  #code: string;
  cachedDataRejected = false;
  cachedDataProduced = false;
  cachedData: Buffer | undefined;

  get sourceMapURL(): string | undefined {
    return sourceMapURLOf(this.#code);
  }

  constructor(code: string, options?: ScriptOptions | string) {
    const str = `${code}`;
    validateScriptOptions(options);
    // Validate syntax eagerly (like V8's Script constructor)
    const scriptOpts = typeof options === 'object' && options !== null ? options : undefined;
    try {
      new Function(str);
    } catch (err) {
      // Vela compiles `Function` as strict, so a sloppy script such as `delete b`
      // is a SyntaxError there. Accept it when the script is not strict and acorn
      // can parse it.
      if (!hasUseStrictDirective(str)) {
        try {
          Parser.parse(str, {
            ecmaVersion: 'latest',
            allowAwaitOutsideFunction: true,
            allowReturnOutsideFunction: true,
          });
          this.#code = str;
          if (scriptOpts?.cachedData !== undefined) {
            this.cachedDataRejected = !cachedDataMatches(scriptOpts.cachedData, str);
          }
          if (scriptOpts?.produceCachedData === true) {
            this.cachedData = encodeCachedData(str);
            this.cachedDataProduced = true;
          }
          return;
        } catch {
          // Fall through to the original syntax error.
        }
      }
      if (err instanceof SyntaxError) {
        const filename = scriptOpts?.filename ?? (typeof options === 'string' ? options : '<anonymous>');
        const pos = syntaxPosition(err);
        attachSyntaxDecoration(err, str, filename, pos.line, pos.column, pos.column + 1);
      }
      throw err;
    }
    this.#code = str;
    if (scriptOpts?.cachedData !== undefined) {
      this.cachedDataRejected = !cachedDataMatches(scriptOpts.cachedData, str);
    }
    if (scriptOpts?.produceCachedData === true) {
      this.cachedData = encodeCachedData(str);
      this.cachedDataProduced = true;
    }
  }

  runInThisContext(options?: RunningScriptOptions): unknown {
    // Script methods take an options object. A filename string is only accepted
    // by the module-level `runInThisContext(code, filename)`.
    if (options !== undefined) validateObject(options, 'options');
    const opts = validateScriptOptions(options);
    // The current global is the context, so a sloppy assignment such as
    // `vmResult = "foo"` creates the global binding.
    return evalInObject(this.#code, globalThis as Record<string, unknown>, opts);
  }

  runInContext(contextifiedObject: Record<string, unknown>, options?: RunningScriptOptions): unknown {
    if (!isContext(contextifiedObject)) {
      throw new ERR_INVALID_ARG_TYPE('contextifiedObject', 'vm.Context', contextifiedObject);
    }
    if (options !== undefined) validateObject(options, 'options');
    const opts = validateScriptOptions(options);
    return evalInObject(this.#code, contextifiedObject, opts);
  }

  runInNewContext(
    contextObject?: Record<string, unknown> | symbol,
    options?: RunningScriptOptions,
  ): unknown {
    // Node reports this call's missing method with the source text `this.runInContext`.
    if (typeof this?.runInContext !== 'function') {
      throw new TypeError('this.runInContext is not a function');
    }
    if (options !== undefined) validateObject(options, 'options');
    const ctx = createContext(contextObject, contextOptionsFromRun(options));
    return this.runInContext(ctx, options);
  }

  createCachedData(): Buffer {
    return encodeCachedData(this.#code);
  }
}

function runOptions(options?: RunningScriptOptions | string): RunningScriptOptions | undefined {
  if (typeof options === 'string') return { filename: options };
  return options;
}

export function createScript(code: string, options?: ScriptOptions | string): Script {
  return new Script(code, options);
}

export function runInThisContext(code: string, options?: RunningScriptOptions | string): unknown {
  const opts = runOptions(options);
  return new Script(code, opts).runInThisContext(opts);
}

export function runInContext(
  code: string,
  contextifiedObject: Record<string, unknown>,
  options?: RunningScriptOptions | string,
): unknown {
  const opts = runOptions(options);
  return new Script(code, opts).runInContext(contextifiedObject, opts);
}

export function runInNewContext(
  code: string,
  contextObject?: Record<string, unknown> | symbol,
  options?: RunningScriptOptions | string,
): unknown {
  const opts = runOptions(options);
  return new Script(code, opts).runInNewContext(contextObject, opts);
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
  const paramNames = params ?? [];
  if (params !== undefined) {
    validateArray(params, 'params');
    for (let i = 0; i < params.length; i++) {
      validateString(params[i], `params[${i}]`);
    }
  }
  validateObject(options, 'options');
  if (options.filename !== undefined) validateString(options.filename, 'options.filename');
  if (options.lineOffset !== undefined) validateInt32(options.lineOffset, 'options.lineOffset');
  if (options.columnOffset !== undefined) validateInt32(options.columnOffset, 'options.columnOffset');
  if (options.produceCachedData !== undefined) validateBoolean(options.produceCachedData, 'options.produceCachedData');
  if (options.cachedData !== undefined) validateBuffer(options.cachedData, 'options.cachedData');
  if (options.parsingContext !== undefined) {
    const parsingContext = options.parsingContext;
    if (typeof parsingContext !== 'object' || parsingContext === null || !contexts.has(parsingContext)) {
      throw new ERR_INVALID_ARG_TYPE('options.parsingContext', 'Context', parsingContext);
    }
  }
  if (options.contextExtensions !== undefined) {
    validateArray(options.contextExtensions, 'options.contextExtensions');
    for (let i = 0; i < options.contextExtensions.length; i++) {
      validateObject(options.contextExtensions[i], `options.contextExtensions[${i}]`);
    }
  }

  const paramList = ArrayPrototypeJoin(paramNames, ', ');
  const ctx = options.parsingContext;
  const exts = options.contextExtensions;
  const filename = scriptFilename(options.filename);
  const lineOffset = options.lineOffset ?? 0;
  const columnOffset = options.columnOffset ?? 0;
  const cacheSource = `${paramList}\n${code}`;
  const rejected = options.cachedData !== undefined && !cachedDataMatches(options.cachedData, cacheSource);
  const produced = options.produceCachedData === true ? encodeCachedData(cacheSource) : undefined;

  const sourceText = `function (${paramList}) {\n${code}\n}`;
  const merged: Record<string, unknown> | undefined = (ctx || (exts && exts.length > 0))
    ? ObjectCreate(null)
    : undefined;
  if (merged && ctx) {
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
  if (merged && exts) {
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
  // The function remembers the realm it was created in. Create it while the
  // parsing context is active, so a later call still sees that context.
  // `new Function` stays here so a syntax error throws from compileFunction.
  let inner: (...args: unknown[]) => unknown;
  if (merged) {
    vmEnter(merged);
    try {
      inner = new Function(...paramNames, code) as (...args: unknown[]) => unknown;
    } finally {
      vmLeave();
    }
  } else {
    inner = new Function(...paramNames, code) as (...args: unknown[]) => unknown;
  }
  const wrapped = function (this: unknown, ...args: unknown[]): unknown {
    if (merged) vmEnter(merged);
    let left = false;
    const leave = (): void => {
      if (merged && !left) {
        left = true;
        vmLeave();
      }
    };
    try {
      return inner.apply(this, args);
    } catch (err) {
      // Leave before rewriting: the stack rewrite reads Error, and a sandbox hides it.
      leave();
      if (err instanceof Error) rewriteCompiledStack(err, filename, lineOffset, columnOffset, code);
      throw err;
    } finally {
      leave();
    }
  };
  ObjectDefineProperty(wrapped, 'toString', {
    configurable: true,
    value: function toString(): string { return sourceText; },
  });
  ObjectDefineProperty(wrapped, 'cachedDataRejected', {
    configurable: true,
    enumerable: true,
    value: rejected,
  });
  ObjectDefineProperty(wrapped, 'cachedDataProduced', {
    configurable: true,
    enumerable: true,
    value: produced !== undefined,
  });
  if (produced !== undefined) {
    ObjectDefineProperty(wrapped, 'cachedData', {
      configurable: true,
      enumerable: true,
      value: produced,
    });
  }
  return wrapped;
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
  createScript,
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
