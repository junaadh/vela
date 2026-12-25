// Ported from Node.js v26.12.1, lib/internal/test_runner/mock/mock.js
// (MIT: see crates/vela-node/LICENSE).

import { codes } from 'node:internal/errors';
import { Module } from 'node:internal/modules/cjs/loader';
import { getOptionValue } from 'node:internal/options';
import { hooks as mockHooks, kBadExportsMessage, kMockSearchParam, mocks } from 'node:internal/test_runner/mock/loader';
import { fileURLToPath, isURL, pathToFileURL, URLParse, type URL } from 'node:internal/url';
import { deprecateProperty, emitExperimentalWarning, kEmptyObject } from 'node:internal/util';
import { debuglog, type DebugImpl } from 'node:internal/util/debuglog';
import {
  validateBoolean,
  validateFunction,
  validateInteger,
  validateObject,
  validateOneOf,
} from 'node:internal/validators';
import { MockTimers } from 'node:internal/test_runner/mock/mock_timers';
import { getCallerLocation } from 'node:internal/test_runner/utils';
import { isBuiltin } from 'node:module';

const {
  ArrayPrototypeFilter,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  Error,
  FunctionPrototypeBind,
  FunctionPrototypeCall,
  ObjectAssign,
  ObjectDefineProperties,
  ObjectDefineProperty,
  ObjectGetOwnPropertyDescriptor,
  ObjectGetOwnPropertyDescriptors,
  ObjectGetPrototypeOf,
  ObjectKeys,
  ObjectSetPrototypeOf,
  ObjectValues,
  Proxy,
  ReflectApply,
  ReflectConstruct,
  ReflectGet,
  SafeMap,
  StringPrototypeIncludes,
  StringPrototypeSlice,
  StringPrototypeStartsWith,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
  ERR_INVALID_STATE,
} = codes;

let debug: DebugImpl = debuglog('test_runner', (fn) => {
  debug = fn;
});

// What Node's loader has here, before a mock replaces `_load`.
const {
  _load,
  _nodeModulePaths,
  _resolveFilename,
} = Module;

function kDefaultFunction(): void {}
const enableModuleMocking = getOptionValue('--experimental-test-module-mocks');
const kSupportedFormats = [
  'builtin',
  'commonjs-typescript',
  'commonjs',
  'json',
  'module-typescript',
  'module',
];
const deprecateNamedExports = deprecateProperty(
  'namedExports',
  'mock.module(): options.namedExports is deprecated. Use options.exports instead.',
);
const deprecateDefaultExport = deprecateProperty(
  'defaultExport',
  'mock.module(): options.defaultExport is deprecated. Use options.exports.default instead.',
);

type ModuleExports = Record<string, unknown>;

/** What `require` gives for a mocked file. */
interface RequiredMock {
  cache: boolean;
  moduleExports: ModuleExports;
  caller: string;
}

interface SharedModuleState {
  __proto__?: null;
  mockExports: Map<string, { __proto__?: null; moduleExports: ModuleExports }>;
  mockMap: Map<string | null, RequiredMock>;
}

let sharedModuleState: SharedModuleState | undefined;

type AnyFn = (...args: unknown[]) => unknown;

export interface MockCall {
  arguments: unknown[];
  error: unknown;
  result: unknown;
  stack: Error;
  target: unknown;
  this: unknown;
}

interface RestoreInfo {
  descriptor?: PropertyDescriptor;
  object?: object;
  original: AnyFn;
  methodName?: string | symbol;
}

class MockFunctionContext {
  #calls: MockCall[];
  #mocks: Map<number, AnyFn>;
  #implementation: AnyFn;
  #restore: RestoreInfo;
  #times: number;

  constructor(implementation: AnyFn, restore: RestoreInfo, times: number) {
    this.#calls = [];
    this.#mocks = new SafeMap();
    this.#implementation = implementation;
    this.#restore = restore;
    this.#times = times;
  }

  get calls(): MockCall[] {
    return ArrayPrototypeSlice(this.#calls, 0);
  }

  callCount(): number {
    return this.#calls.length;
  }

  mockImplementation(implementation: AnyFn): void {
    validateFunction(implementation, 'implementation');
    this.#implementation = implementation;
  }

  mockImplementationOnce(implementation: AnyFn, onCall?: number): void {
    validateFunction(implementation, 'implementation');
    const nextCall = this.#calls.length;
    const call = onCall ?? nextCall;
    validateInteger(call, 'onCall', nextCall);
    this.#mocks.set(call, implementation);
  }

  restore(): void {
    const { descriptor, object, original, methodName } = this.#restore;

    if ((typeof methodName === 'string' || typeof methodName === 'symbol') && object && descriptor) {
      ObjectDefineProperty(object, methodName, { __proto__: null, ...descriptor });
    } else {
      this.#implementation = original;
    }
  }

  resetCalls(): void {
    this.#calls = [];
  }

  trackCall(call: MockCall): void {
    ArrayPrototypePush(this.#calls, call);
  }

  nextImpl(): AnyFn {
    const nextCall = this.#calls.length;
    const mock = this.#mocks.get(nextCall);
    const impl = mock ?? this.#implementation;

    if (nextCall + 1 === this.#times) {
      this.restore();
    }

    this.#mocks.delete(nextCall);
    return impl;
  }
}

const nextImpl = MockFunctionContext.prototype.nextImpl;
const restoreFn = MockFunctionContext.prototype.restore;
const trackCall = MockFunctionContext.prototype.trackCall;
delete (MockFunctionContext.prototype as { trackCall?: unknown }).trackCall;
delete (MockFunctionContext.prototype as { nextImpl?: unknown }).nextImpl;

interface PropertyAccess {
  type: 'get' | 'set';
  value: unknown;
  stack: Error;
}

class MockPropertyContext {
  #object: Record<PropertyKey, unknown>;
  #propertyName: string | symbol;
  #value: unknown;
  #originalValue: unknown;
  #descriptor: PropertyDescriptor;
  #accesses: PropertyAccess[];
  #onceValues: Map<number, unknown>;

  constructor(object: Record<PropertyKey, unknown>, propertyName: string | symbol, value?: unknown, hasValue = false) {
    this.#onceValues = new SafeMap();
    this.#accesses = [];
    this.#object = object;
    this.#propertyName = propertyName;
    this.#originalValue = object[propertyName];
    this.#value = hasValue ? value : this.#originalValue;
    const desc = ObjectGetOwnPropertyDescriptor(object, propertyName);
    if (!desc) {
      throw new ERR_INVALID_ARG_VALUE(
        'propertyName', propertyName, 'is not a property of the object',
      );
    }
    this.#descriptor = desc;

    const { configurable, enumerable } = this.#descriptor;
    ObjectDefineProperty(object, propertyName, {
      __proto__: null,
      configurable,
      enumerable,
      get: () => {
        const nextValue = this.#getAccessValue(this.#value);
        const access: PropertyAccess = {
          type: 'get',
          value: nextValue,
          stack: new Error(),
        };
        ArrayPrototypePush(this.#accesses, access);
        return nextValue;
      },
      set: (val: unknown) => {
        this.mockImplementation(val);
      },
    });
  }

  get accesses(): PropertyAccess[] {
    return ArrayPrototypeSlice(this.#accesses, 0);
  }

  accessCount(): number {
    return this.#accesses.length;
  }

  mockImplementation(value: unknown): void {
    if (!this.#descriptor.writable) {
      throw new ERR_INVALID_ARG_VALUE(
        'propertyName', this.#propertyName, 'cannot be set',
      );
    }
    const nextValue = this.#getAccessValue(value);
    const access: PropertyAccess = {
      type: 'set',
      value: nextValue,
      stack: new Error(),
    };
    ArrayPrototypePush(this.#accesses, access);
    this.#value = nextValue;
  }

  #getAccessValue(value: unknown): unknown {
    const accessIndex = this.#accesses.length;
    if (this.#onceValues.has(accessIndex)) {
      const accessValue = this.#onceValues.get(accessIndex);
      this.#onceValues.delete(accessIndex);
      return accessValue;
    }
    return value;
  }

  mockImplementationOnce(value: unknown, onAccess?: number): void {
    const nextAccess = this.#accesses.length;
    const accessIndex = onAccess ?? nextAccess;
    validateInteger(accessIndex, 'onAccess', nextAccess);
    this.#onceValues.set(accessIndex, value);
  }

  resetAccesses(): void {
    this.#accesses = [];
  }

  restore(): void {
    ObjectDefineProperty(this.#object, this.#propertyName, {
      __proto__: null,
      ...this.#descriptor,
      value: this.#originalValue,
    });
  }
}

const restoreProperty = MockPropertyContext.prototype.restore;

interface MockEntry {
  ctx: MockFunctionContext | MockPropertyContext | MockModuleContext;
  restore: (this: MockEntry['ctx']) => void;
}

interface ModuleMockSetup {
  __proto__?: null;
  baseURL: string;
  cache: boolean;
  caller: string;
  cjsPath: string | null;
  format: string | null | undefined;
  fullPath: string | null;
  moduleExports: ModuleExports;
  sharedState: SharedModuleState;
  specifier: string;
}

interface ModuleRestore {
  __proto__?: null;
  baseURL: string;
  cached: boolean;
  cjsPath: string | null;
  cjsCached: boolean;
  cjsValue: Module | undefined;
  fullPath: string | null;
  value: Module | undefined;
}

/** A module's own file as `Module._cache` has it: none for one that is not a file. */
function cachedModule(path: string | null): Module | undefined {
  return path === null ? undefined : Module._cache[path];
}

function forgetModule(path: string | null): void {
  if (path !== null) delete Module._cache[path];
}

class MockModuleContext {
  #restore: ModuleRestore | undefined;
  #sharedState: SharedModuleState;

  constructor({
    baseURL,
    cache,
    caller,
    cjsPath,
    format,
    fullPath,
    moduleExports,
    sharedState,
    specifier,
  }: ModuleMockSetup) {
    const config = {
      __proto__: null,
      cache,
      moduleExports,
      caller,
    };

    sharedState.mockMap.set(baseURL, config);
    sharedState.mockMap.set(fullPath, config);
    // For dual packages (e.g., a package with a "exports" field that exposes
    // both ESM and CJS entry points), the file selected by the ESM resolver
    // (used to compute fullPath) may differ from the one selected by CJS
    // require(). Register the CJS-resolved path so that require() also picks
    // up the mock. See https://github.com/nodejs/node/issues/58231.
    if (cjsPath !== null && cjsPath !== fullPath) {
      sharedState.mockMap.set(cjsPath, config);
    }

    this.#sharedState = sharedState;
    this.#restore = {
      __proto__: null,
      baseURL,
      cached: fullPath !== null && fullPath in Module._cache,
      cjsPath,
      cjsCached: cjsPath !== null && cjsPath !== fullPath &&
        cjsPath in Module._cache,
      cjsValue: cjsPath !== fullPath ? cachedModule(cjsPath) : undefined,
      fullPath,
      value: cachedModule(fullPath),
    };

    const mock = mocks.get(baseURL);

    if (mock?.active) {
      debug('already mocking "%s"', baseURL);
      throw new ERR_INVALID_STATE(
        `Cannot mock '${specifier}'. The module is already mocked.`,
      );
    } else {
      const localVersion = mock?.localVersion ?? 0;

      debug('new mock version %d for "%s"', localVersion, baseURL);
      mocks.set(baseURL, {
        __proto__: null,
        url: baseURL,
        cache,
        exportNames: ArrayPrototypeFilter(ObjectKeys(moduleExports), (k) => k !== 'default'),
        hasDefaultExport: 'default' in moduleExports,
        format,
        localVersion,
        active: true,
      });
    }

    forgetModule(fullPath);
    if (cjsPath !== fullPath) {
      forgetModule(cjsPath);
    }
    sharedState.mockExports.set(baseURL, {
      __proto__: null,
      moduleExports,
    });
  }

  restore(): void {
    if (this.#restore === undefined) {
      return;
    }
    const { baseURL, cached, cjsCached, cjsPath, cjsValue, fullPath, value } = this.#restore;

    // Delete the mock CJS cache entry. If the module was previously in the
    // cache then restore the old value.
    forgetModule(fullPath);

    if (cached && fullPath !== null && value !== undefined) {
      Module._cache[fullPath] = value;
    }

    if (cjsPath !== null && cjsPath !== fullPath) {
      forgetModule(cjsPath);
      if (cjsCached && cjsValue !== undefined) {
        Module._cache[cjsPath] = cjsValue;
      }
    }

    const mock = mocks.get(baseURL);

    if (mock !== undefined) {
      mock.active = false;
      mock.localVersion++;
    }

    this.#sharedState.mockMap.delete(baseURL);
    this.#sharedState.mockMap.delete(fullPath);
    if (cjsPath !== null && cjsPath !== fullPath) {
      this.#sharedState.mockMap.delete(cjsPath);
    }
    this.#restore = undefined;
  }
}

const { restore: restoreModule } = MockModuleContext.prototype;

interface MockModuleOptions {
  cache?: boolean;
  exports?: ModuleExports;
  namedExports?: ModuleExports;
  defaultExport?: unknown;
}

interface MockFnOptions {
  times?: number;
}

interface MockMethodOptions {
  getter?: boolean;
  setter?: boolean;
  times?: number;
}

export type MockedFunction = AnyFn & { mock: MockFunctionContext };

class MockTracker {
  #mocks: MockEntry[] = [];
  #timers: MockTimers | undefined;
  /** What the code of mocked modules reads. */
  declare _mockExports?: SharedModuleState['mockExports'];

  get timers(): MockTimers {
    this.#timers ??= new MockTimers();
    return this.#timers;
  }

  fn(
    original: AnyFn | MockFnOptions = function() {},
    implementation: AnyFn | MockFnOptions = original,
    options: MockFnOptions = kEmptyObject as MockFnOptions,
  ): MockedFunction {
    if (original !== null && typeof original === 'object') {
      options = original;
      original = function() {};
      implementation = original;
    } else if (implementation !== null && typeof implementation === 'object') {
      options = implementation;
      implementation = original;
    }

    validateFunction(original, 'original');
    validateFunction(implementation, 'implementation');
    validateObject(options, 'options');
    const { times = Infinity } = options;
    validateTimes(times, 'options.times');
    const ctx = new MockFunctionContext(
      implementation as AnyFn,
      { original: original as AnyFn },
      times,
    );
    return this.#setupMock(ctx, original as AnyFn);
  }

  method(
    objectOrFunction: object | AnyFn,
    methodName: string | symbol,
    implementation: AnyFn | MockMethodOptions = kDefaultFunction,
    options: MockMethodOptions = kEmptyObject as MockMethodOptions,
  ): MockedFunction {
    validateStringOrSymbol(methodName, 'methodName');
    if (typeof objectOrFunction !== 'function') {
      validateObject(objectOrFunction, 'object');
    }

    if (implementation !== null && typeof implementation === 'object') {
      options = implementation;
      implementation = kDefaultFunction;
    }

    validateFunction(implementation, 'implementation');
    validateObject(options, 'options');

    const {
      getter = false,
      setter = false,
      times = Infinity,
    } = options;

    validateBoolean(getter, 'options.getter');
    validateBoolean(setter, 'options.setter');
    validateTimes(times, 'options.times');

    if (setter && getter) {
      throw new ERR_INVALID_ARG_VALUE(
        'options.setter', setter, "cannot be used with 'options.getter'",
      );
    }
    const descriptor = findMethodOnPrototypeChain(objectOrFunction, methodName);

    let original: unknown;

    if (getter) {
      original = descriptor?.get;
    } else if (setter) {
      original = descriptor?.set;
    } else {
      original = descriptor?.value;
    }

    if (typeof original !== 'function' || !descriptor) {
      throw new ERR_INVALID_ARG_VALUE(
        'methodName', original, 'must be a method',
      );
    }

    const restore: RestoreInfo = {
      descriptor,
      object: objectOrFunction,
      original: original as AnyFn,
      methodName,
    };
    const impl = implementation === kDefaultFunction ? (original as AnyFn) : (implementation as AnyFn);
    const ctx = new MockFunctionContext(impl, restore, times);
    const mock = this.#setupMock(ctx, original as AnyFn);
    const mockDescriptor: PropertyDescriptor = {
      __proto__: null,
      configurable: descriptor.configurable,
      enumerable: descriptor.enumerable,
    } as PropertyDescriptor;

    if (getter) {
      mockDescriptor.get = mock;
      mockDescriptor.set = descriptor.set;
    } else if (setter) {
      mockDescriptor.get = descriptor.get;
      mockDescriptor.set = mock;
    } else {
      mockDescriptor.writable = descriptor.writable;
      mockDescriptor.value = mock;
    }

    ObjectDefineProperty(objectOrFunction, methodName, mockDescriptor);

    return mock;
  }

  getter(
    object: object,
    methodName: string | symbol,
    implementation: AnyFn | MockMethodOptions = kDefaultFunction,
    options: MockMethodOptions = kEmptyObject as MockMethodOptions,
  ): MockedFunction {
    if (implementation !== null && typeof implementation === 'object') {
      options = implementation;
      implementation = kDefaultFunction;
    } else {
      validateObject(options, 'options');
    }

    const { getter = true } = options;

    if (getter === false) {
      throw new ERR_INVALID_ARG_VALUE('options.getter', getter, 'cannot be false');
    }

    return this.method(object, methodName, implementation, {
      ...options,
      getter,
    });
  }

  setter(
    object: object,
    methodName: string | symbol,
    implementation: AnyFn | MockMethodOptions = kDefaultFunction,
    options: MockMethodOptions = kEmptyObject as MockMethodOptions,
  ): MockedFunction {
    if (implementation !== null && typeof implementation === 'object') {
      options = implementation;
      implementation = kDefaultFunction;
    } else {
      validateObject(options, 'options');
    }

    const { setter = true } = options;

    if (setter === false) {
      throw new ERR_INVALID_ARG_VALUE('options.setter', setter, 'cannot be false');
    }

    return this.method(object, methodName, implementation, {
      ...options,
      setter,
    });
  }

  property(
    object: Record<PropertyKey, unknown>,
    propertyName: string | symbol,
    value?: unknown,
  ): Record<PropertyKey, unknown> & { mock: MockPropertyContext } {
    validateObject(object, 'object');
    validateStringOrSymbol(propertyName, 'propertyName');

    const ctx = new MockPropertyContext(object, propertyName, value, arguments.length > 2);
    ArrayPrototypePush(this.#mocks, {
      __proto__: null,
      ctx,
      restore: restoreProperty as MockEntry['restore'],
    });

    return new Proxy(object, {
      get(target: Record<PropertyKey, unknown>, property: string | symbol, receiver: unknown): unknown {
        if (property === 'mock') {
          return ctx;
        }
        return ReflectGet(target, property, receiver);
      },
    }) as Record<PropertyKey, unknown> & { mock: MockPropertyContext };
  }

  module(specifier: string | URL, options: MockModuleOptions = kEmptyObject): MockModuleContext {
    emitExperimentalWarning('Module mocking');
    if (typeof specifier !== 'string') {
      if (!isURL(specifier))
        throw new ERR_INVALID_ARG_TYPE('specifier', ['string', 'URL'], specifier);
      specifier = `${specifier}`;
    }
    validateObject(options, 'options');
    debug('module mock entry, specifier = "%s", options = %o', specifier, options);

    const {
      cache,
      moduleExports,
    } = normalizeModuleMockOptions(options);

    const sharedState = setupSharedModuleState();
    const mockSpecifier = StringPrototypeStartsWith(specifier, 'node:') ?
      StringPrototypeSlice(specifier, 5) : specifier;

    // Get the file that called this function.
    const { 2: filename } = getCallerLocation();
    // If the caller is already a file URL, use it as is. Otherwise, convert it.
    const hasFileProtocol = StringPrototypeStartsWith(filename, 'file://');
    const caller = hasFileProtocol ? filename : pathToFileURL(filename).href;
    const { resolveSync } = require('node:internal/modules/esm/hooked_loader') as typeof import('node:internal/modules/esm/hooked_loader');
    const { format, url } = resolveSync(caller, mockSpecifier);
    debug('module mock, url = "%s", format = "%s", caller = "%s"', url, format, caller);
    if (format) { // Format is not yet known for ambiguous files when detection is enabled.
      validateOneOf(format, 'format', kSupportedFormats);
    }
    const baseURL = URLParse(url);

    if (!baseURL) {
      throw new ERR_INVALID_ARG_VALUE(
        'specifier', specifier, 'cannot compute URL',
      );
    }

    if (baseURL.searchParams.has(kMockSearchParam)) {
      throw new ERR_INVALID_STATE(
        `Cannot mock '${specifier}'. The module is already mocked.`,
      );
    }

    const fullPath = StringPrototypeStartsWith(url, 'file://') ?
      fileURLToPath(url) : null;
    // For dual packages, the ESM resolver may return a different file than
    // CJS require() would for the same specifier (e.g., when a package's
    // "exports" field points to different files for the "import" and
    // "require" conditions). Compute the CJS-resolved path so that
    // require() of a mocked module also picks up the mock.
    // See https://github.com/nodejs/node/issues/58231.
    const cjsPath = resolveAsCJS(mockSpecifier, caller, fullPath);
    const ctx = new MockModuleContext({
      __proto__: null,
      baseURL: baseURL.href,
      cache,
      caller,
      cjsPath,
      format,
      fullPath,
      moduleExports,
      sharedState,
      specifier: mockSpecifier,
    });

    ArrayPrototypePush(this.#mocks, {
      __proto__: null,
      ctx,
      restore: restoreModule as MockEntry['restore'],
    });
    return ctx;
  }

  reset(): void {
    this.restoreAll();
    this.#timers?.reset();
    this.#mocks = [];
  }

  restoreAll(): void {
    for (let i = 0; i < this.#mocks.length; i++) {
      const { ctx, restore } = this.#mocks[i];
      FunctionPrototypeCall(restore, ctx);
    }
  }

  #setupMock(ctx: MockFunctionContext, fnToMatch: AnyFn): MockedFunction {
    const mock = new Proxy(fnToMatch, {
      apply(_fn: AnyFn, thisArg: unknown, argList: unknown[]): unknown {
        const fn = FunctionPrototypeCall(nextImpl, ctx);
        let result: unknown;
        let error: unknown;

        try {
          result = ReflectApply(fn, thisArg, argList);
        } catch (err) {
          error = err;
          throw err;
        } finally {
          FunctionPrototypeCall(trackCall, ctx, {
            __proto__: null,
            arguments: argList,
            error,
            result,
            stack: new Error(),
            target: undefined,
            this: thisArg,
          });
        }

        return result;
      },
      construct(target: AnyFn, argList: unknown[], newTarget: Function): object {
        const realTarget = FunctionPrototypeCall(nextImpl, ctx);
        let result: object | undefined;
        let error: unknown;

        try {
          result = ReflectConstruct(realTarget, argList, newTarget) as object;
        } catch (err) {
          error = err;
          throw err;
        } finally {
          FunctionPrototypeCall(trackCall, ctx, {
            __proto__: null,
            arguments: argList,
            error,
            result,
            stack: new Error(),
            target,
            this: result,
          });
        }

        return result;
      },
      get(target: AnyFn, property: string | symbol, receiver: unknown): unknown {
        if (property === 'mock') {
          return ctx;
        }

        return ReflectGet(target, property, receiver);
      },
    }) as MockedFunction;

    ArrayPrototypePush(this.#mocks, {
      __proto__: null,
      ctx,
      restore: restoreFn as MockEntry['restore'],
    });
    return mock;
  }
}

function normalizeModuleMockOptions(options: MockModuleOptions): { __proto__?: null; cache: boolean; moduleExports: ModuleExports } {
  const { cache = false } = options;
  validateBoolean(cache, 'options.cache');

  const hasExports = 'exports' in options;
  const hasNamedExports = 'namedExports' in options;
  const hasDefaultExport = 'defaultExport' in options;

  deprecateNamedExports(options);
  deprecateDefaultExport(options);

  const moduleExports: ModuleExports = { __proto__: null };

  if (hasExports) {
    validateObject(options.exports, 'options.exports');
  }

  if (hasNamedExports) {
    validateObject(options.namedExports, 'options.namedExports');
  }

  if (hasExports && (hasNamedExports || hasDefaultExport)) {
    let reason = "cannot be used with 'options.namedExports'";

    if (hasDefaultExport) {
      reason = hasNamedExports ?
        "cannot be used with 'options.namedExports' or 'options.defaultExport'" :
        "cannot be used with 'options.defaultExport'";
    }

    throw new ERR_INVALID_ARG_VALUE('options.exports', options.exports, reason);
  }

  if (hasExports) {
    copyOwnProperties(options.exports as ModuleExports, moduleExports);
  }

  if (hasNamedExports) {
    copyOwnProperties(options.namedExports as ModuleExports, moduleExports);
  }

  if (hasDefaultExport) {
    ObjectDefineProperty(
      moduleExports,
      'default',
      ObjectAssign({ __proto__: null }, ObjectGetOwnPropertyDescriptor(options, 'defaultExport')),
    );
  }

  return {
    __proto__: null,
    cache,
    moduleExports,
  };
}

function copyOwnProperties(from: ModuleExports, to: ModuleExports): void {
  const descriptors = ObjectGetOwnPropertyDescriptors(from);

  const descValues = ObjectValues(descriptors);
  for (let i = 0; i < descValues.length; ++i) {
    ObjectSetPrototypeOf(descValues[i], null);
  }

  ObjectDefineProperties(to, descriptors);
}

function setupSharedModuleState(): SharedModuleState {
  if (sharedModuleState === undefined) {
    const { mock } = require('node:test') as { mock: MockTracker };
    const mockExports: SharedModuleState['mockExports'] = new SafeMap();
    const { registerHooks } = require('node:internal/modules/customization_hooks') as typeof import('node:internal/modules/customization_hooks');

    registerHooks(mockHooks);

    sharedModuleState = {
      __proto__: null,
      mockExports,
      mockMap: new SafeMap(),
    };
    mock._mockExports = mockExports;
    Module._load = FunctionPrototypeBind(cjsMockModuleLoad, sharedModuleState) as typeof Module._load;
  }

  return sharedModuleState;
}

function cjsMockModuleLoad(this: SharedModuleState, request: string, parent?: Module | null, isMain?: boolean): unknown {
  // Imported mocked URLs may re-enter Module._load with the mock query attached.
  // Strip it to pass into methods that expect a normal request.
  // TODO(joyeecheung): it might be better to strip the search params from the filename in
  // the translator but that might have a bigger blast radius as other mocker might have also
  // come to rely on this to create multiple cache identities for the same module.
  try {
    const parsedRequest = URLParse(request);
    if (parsedRequest?.searchParams.has(kMockSearchParam)) {
      parsedRequest.searchParams.delete(kMockSearchParam);
      request = parsedRequest.href;
    }
  } catch {
    // Not a valid URL, treat as a normal request.
  }

  let resolved: string;

  if (isBuiltin(request)) {
    resolved = ensureNodeScheme(request);
  } else {
    resolved = _resolveFilename(request, parent, isMain);
  }

  const config = this.mockMap.get(resolved);
  if (config === undefined) {
    return _load(request, parent, isMain);
  }

  const {
    cache,
    caller,
    moduleExports,
  } = config;

  if (cache && Module._cache[resolved]) {
    // The CJS cache entry is deleted when the mock is configured. If it has
    // been repopulated, return the exports from that entry.
    return Module._cache[resolved].exports;
  }

  const hasDefaultExport = 'default' in moduleExports;
  const modExports = hasDefaultExport ? moduleExports.default : {};
  const exportNames = ArrayPrototypeFilter(ObjectKeys(moduleExports), (k) => k !== 'default');

  if ((typeof modExports !== 'object' || modExports === null) &&
      exportNames.length > 0) {
    throw new Error(kBadExportsMessage);
  }

  for (let i = 0; i < exportNames.length; ++i) {
    const name = exportNames[i];
    const descriptor = ObjectGetOwnPropertyDescriptor(moduleExports, name) as PropertyDescriptor;
    ObjectDefineProperty(modExports as object, name, descriptor);
  }

  if (cache) {
    // Vela: Node gives the caller's URL for the parent, which has no `children`.
    const entry = new Module(resolved, undefined);

    entry.exports = modExports;
    entry.filename = resolved;
    entry.loaded = true;
    entry.paths = _nodeModulePaths(entry.path);
    Module._cache[resolved] = entry;
  }

  return modExports;
}

// Resolve `specifier` using CJS resolution rules so that mocks for dual
// packages (e.g., a package whose "exports" field points to different files
// for the "import" and "require" conditions) also intercept require().
// Returns an absolute file path on success, or null when the specifier cannot
// be resolved as CJS (for example, when the package is ESM-only or when it is
// a non-file URL such as data: or node:).
function resolveAsCJS(specifier: string, callerURL: string, esmFullPath: string | null): string | null {
  if (isBuiltin(specifier) ||
      StringPrototypeStartsWith(specifier, 'node:') ||
      StringPrototypeStartsWith(specifier, 'data:')) {
    return null;
  }

  let parentPath: string;
  if (StringPrototypeStartsWith(callerURL, 'file://')) {
    try {
      parentPath = fileURLToPath(callerURL);
    } catch {
      return null;
    }
  } else {
    return null;
  }

  try {
    const tmpModule = new Module(parentPath, null);
    tmpModule.paths = _nodeModulePaths(parentPath);
    const resolved = _resolveFilename(specifier, tmpModule, false);
    if (typeof resolved !== 'string') {
      return null;
    }
    // If the resolution matches what the ESM resolver picked, there is
    // nothing additional to register.
    if (resolved === esmFullPath) {
      return esmFullPath;
    }
    // If the resolution returned something that is not a filesystem path
    // (e.g., a builtin id without a slash or backslash), ignore it.
    if (!StringPrototypeIncludes(resolved, '/') &&
        !StringPrototypeIncludes(resolved, '\\')) {
      return null;
    }
    return resolved;
  } catch {
    return null;
  }
}

function validateStringOrSymbol(value: unknown, name: string): void {
  if (typeof value !== 'string' && typeof value !== 'symbol') {
    throw new ERR_INVALID_ARG_TYPE(name, ['string', 'symbol'], value);
  }
}

function validateTimes(value: unknown, name: string): void {
  if (value === Infinity) {
    return;
  }

  validateInteger(value, name, 1);
}

function findMethodOnPrototypeChain(instance: object, methodName: string | symbol): PropertyDescriptor | undefined {
  let host: object | null = instance;
  let descriptor: PropertyDescriptor | undefined;

  while (host !== null) {
    descriptor = ObjectGetOwnPropertyDescriptor(host, methodName);

    if (descriptor) {
      break;
    }

    host = ObjectGetPrototypeOf(host);
  }

  return descriptor;
}

function ensureNodeScheme(specifier: string): string {
  if (!StringPrototypeStartsWith(specifier, 'node:')) {
    return `node:${specifier}`;
  }

  return specifier;
}

if (!enableModuleMocking) {
  Reflect.deleteProperty(MockTracker.prototype, 'module');
}

export {
  ensureNodeScheme,
  MockFunctionContext,
  MockPropertyContext,
  MockTracker,
};
