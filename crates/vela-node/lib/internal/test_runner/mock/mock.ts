// Ported from Node.js v26.12.1, lib/internal/test_runner/mock/mock.js
// (MIT: see crates/vela-node/LICENSE).

import { codes } from 'node:internal/errors';
import { kEmptyObject } from 'node:internal/util';
import {
  validateBoolean,
  validateFunction,
  validateInteger,
  validateObject,
} from 'node:internal/validators';
import { MockTimers } from 'node:internal/test_runner/mock/mock_timers';

const {
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  Error,
  FunctionPrototypeCall,
  ObjectDefineProperty,
  ObjectGetOwnPropertyDescriptor,
  ObjectGetPrototypeOf,
  Proxy,
  ReflectApply,
  ReflectConstruct,
  ReflectGet,
  SafeMap,
  StringPrototypeStartsWith,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
  ERR_INVALID_ARG_VALUE,
} = codes;

function kDefaultFunction(): void {}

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
  ctx: MockFunctionContext | MockPropertyContext;
  restore: (this: MockFunctionContext | MockPropertyContext) => void;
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
      restore: restoreProperty as (this: MockFunctionContext | MockPropertyContext) => void,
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
      restore: restoreFn as (this: MockFunctionContext | MockPropertyContext) => void,
    });
    return mock;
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

export {
  ensureNodeScheme,
  MockFunctionContext,
  MockPropertyContext,
  MockTracker,
};
