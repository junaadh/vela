// Ported from Node.js v26.12.1, lib/domain.js (MIT: see crates/vela-node/LICENSE).
// Left out: DEP0097, for addons that call back into a domain by the old `MakeCallback`.

import { createHook } from 'node:async_hooks';
import EventEmitter, { type EventEmitter as Emitter } from 'node:events';
import { codes } from 'node:internal/errors';
import { WeakReference } from 'node:internal/util';

const {
  ArrayPrototypeEvery,
  ArrayPrototypeIndexOf,
  ArrayPrototypeLastIndexOf,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ArrayPrototypeSplice,
  FunctionPrototypeCall,
  ObjectDefineProperty,
  Promise,
  ReflectApply,
  SafeMap,
  SafeWeakMap,
  Symbol,
  Error,
  ObjectIs,
} = primordials;

const {
  ERR_UNHANDLED_ERROR,
} = codes;

interface DomainError {
  domain?: Domain;
  domainEmitter?: unknown;
  domainBound?: unknown;
  domainThrown?: boolean;
}

const kWeak: unique symbol = Symbol('kWeak') as typeof kWeak;

const stack: Domain[] = [];
// The active domain is always the one that we're currently in.
let activeDomain: Domain | null | undefined = null;
let currentDomain: Domain | null | undefined = null;

ObjectDefineProperty(process, 'domain', {
  __proto__: null,
  enumerable: true,
  get(): Domain | null | undefined {
    return currentDomain;
  },
  set(arg: Domain | null | undefined): void {
    currentDomain = arg;
  },
});

function activate(domain: Domain | null | undefined): void {
  activeDomain = currentDomain = domain;
}

const vmPromises: WeakMap<object, Domain> = new SafeWeakMap();
const pairing: Map<number, WeakReference<Domain>> = new SafeMap();
const asyncHook = createHook({
  init(asyncId: number, type: string, triggerAsyncId: number, resource: object): void {
    if (currentDomain !== null && currentDomain !== undefined) {
      // If this operation is created while in a domain, let's mark it
      pairing.set(asyncId, currentDomain[kWeak]);
      // Promises from other contexts, such as with the VM module, should not
      // have a domain property as it can be used to escape the sandbox.
      if (type !== 'PROMISE' || resource instanceof Promise) {
        ObjectDefineProperty(resource, 'domain', {
          __proto__: null,
          configurable: true,
          enumerable: false,
          value: currentDomain,
          writable: true,
        });
      // Because promises from other contexts don't get a domain field,
      // the domain needs to be held alive another way. Stuffing it in a
      // weakmap connected to the promise lifetime can fix that.
      } else {
        vmPromises.set(resource, currentDomain);
      }
    }
  },
  before(asyncId: number): void {
    const current = pairing.get(asyncId);
    if (current !== undefined) { // Enter domain for this cb
      // We will get the domain through current.get(), because the resource
      // object's .domain property makes sure it is not garbage collected.
      // However, we do need to make the reference to the domain non-weak,
      // so that it cannot be garbage collected before the after() hook.
      current.incRef();
      current.get()?.enter();
    }
  },
  after(asyncId: number): void {
    const current = pairing.get(asyncId);
    if (current !== undefined) { // Exit domain for this cb
      const domain = current.get();
      current.decRef();
      domain?.exit();
    }
  },
  destroy(asyncId: number): void {
    pairing.delete(asyncId); // cleaning up
  },
});

// Domain uses the stacking capability of setUncaughtExceptionCaptureCallback
// to coexist with other callbacks (e.g., REPL).
const { setUncaughtExceptionCaptureCallback } = process;

function updateExceptionCapture(): void {
  setUncaughtExceptionCaptureCallback(null);
  if (ArrayPrototypeEvery(stack, (domain: Domain) => domain.listenerCount('error') === 0)) {
    return;
  }
  setUncaughtExceptionCaptureCallback((er: unknown) => {
    currentDomain?._errorHandler(er);
  });
}

function domainUncaughtExceptionClear(): void {
  stack.length = 0;
  activate(null);
  updateExceptionCapture();
}

process.on('newListener', (name: unknown, listener: unknown) => {
  if (name === 'uncaughtException' && listener !== domainUncaughtExceptionClear) {
    process.removeListener('uncaughtException', domainUncaughtExceptionClear);
    process.prependListener('uncaughtException', domainUncaughtExceptionClear);
  }
});

process.on('removeListener', (name: unknown, listener: unknown) => {
  if (name === 'uncaughtException' && listener !== domainUncaughtExceptionClear) {
    const listeners = process.listeners('uncaughtException');
    if (listeners.length === 1 && listeners[0] === domainUncaughtExceptionClear) {
      process.removeListener('uncaughtException', domainUncaughtExceptionClear);
    }
  }
});

class Domain extends EventEmitter {
  members: Emitter[] = [];
  [kWeak]: WeakReference<Domain>;

  constructor() {
    super();
    this[kWeak] = new WeakReference<Domain>(this);
    asyncHook.enable();

    this.on('removeListener', updateExceptionCapture);
    this.on('newListener', updateExceptionCapture);
  }

  enter(): void {
    activate(this);
    ArrayPrototypePush(stack, this);
    updateExceptionCapture();
  }

  exit(): void {
    const index = ArrayPrototypeLastIndexOf(stack, this);
    if (index === -1) return;
    ArrayPrototypeSplice(stack, index);
    activate(stack.length === 0 ? undefined : stack[stack.length - 1]);
    updateExceptionCapture();
  }

  _errorHandler(er: unknown): boolean {
    let caught = false;
    if ((typeof er === 'object' && er !== null) || typeof er === 'function') {
      const error = er as DomainError;
      ObjectDefineProperty(error, 'domain', {
        __proto__: null,
        configurable: true,
        enumerable: false,
        value: this,
        writable: true,
      });
      error.domainThrown = true;
    }
    while (activeDomain === this) {
      this.exit();
    }
    if (stack.length === 0) {
      if (this.listenerCount('error') > 0) {
        setUncaughtExceptionCaptureCallback(null);
        try {
          caught = this.emit('error', er);
        } finally {
          updateExceptionCapture();
        }
      }
    } else {
      try {
        caught = this.emit('error', er);
      } catch (er2) {
        updateExceptionCapture();
        if (stack.length > 0) {
          const outer = stack[stack.length - 1];
          activate(outer);
          caught = outer._errorHandler(er2);
        } else {
          throw er2;
        }
      }
    }
    domainUncaughtExceptionClear();
    return caught;
  }

  add(ee: Emitter): void {
    if (ee.domain === this) return;
    if (ee.domain instanceof Domain) {
      ee.domain.remove(ee);
    }
    if (this.domain instanceof Domain && ee instanceof Domain) {
      for (let d: Domain | null | undefined = this.domain; d; d = d.domain instanceof Domain ? d.domain : null) {
        if (ee === d) return;
      }
    }
    ObjectDefineProperty(ee, 'domain', {
      __proto__: null,
      configurable: true,
      enumerable: false,
      value: this,
      writable: true,
    });
    ArrayPrototypePush(this.members, ee);
  }

  remove(ee: Emitter): void {
    ee.domain = null;
    const index = ArrayPrototypeIndexOf(this.members, ee);
    if (index !== -1) {
      ArrayPrototypeSplice(this.members, index, 1);
    }
  }

  run<T>(fn: (...args: unknown[]) => T, ...args: unknown[]): T {
    this.enter();
    const ret = ReflectApply(fn, this, args) as T;
    this.exit();
    return ret;
  }

  intercept<T>(cb: (...args: unknown[]) => T): (this: unknown, ...args: unknown[]) => T | undefined {
    const self = this;
    function runIntercepted(this: unknown, ...fnargs: unknown[]): T | undefined {
      const head = fnargs[0];
      if (head && head instanceof Error) {
        const error = head as Error & DomainError;
        error.domainBound = cb;
        error.domainThrown = false;
        ObjectDefineProperty(error, 'domain', {
          __proto__: null,
          configurable: true,
          enumerable: false,
          value: self,
          writable: true,
        });
        self.emit('error', error);
        return undefined;
      }
      self.enter();
      const ret = ReflectApply(cb, this, ArrayPrototypeSlice(fnargs, 1)) as T;
      self.exit();
      return ret;
    }
    return runIntercepted;
  }

  bind<T>(cb: (...args: unknown[]) => T): (this: unknown, ...args: unknown[]) => T {
    const self = this;
    function runBound(this: unknown, ...fnargs: unknown[]): T {
      self.enter();
      const ret = ReflectApply(cb, this, fnargs) as T;
      self.exit();
      return ret;
    }
    ObjectDefineProperty(runBound, 'domain', {
      __proto__: null,
      configurable: true,
      enumerable: false,
      value: this,
      writable: true,
    });
    return runBound;
  }
}

function create(): Domain {
  return new Domain();
}

EventEmitter.usingDomains = true;

const eventInit = EventEmitter.init;
EventEmitter.init = function(this: Emitter, opts?: Parameters<typeof eventInit>[0]): void {
  ObjectDefineProperty(this, 'domain', {
    __proto__: null,
    configurable: true,
    enumerable: false,
    value: null,
    writable: true,
  });
  if (activeDomain && !(this instanceof Domain)) {
    this.domain = activeDomain;
  }
  FunctionPrototypeCall(eventInit, this, opts);
};

const eventEmit = EventEmitter.prototype.emit;
EventEmitter.prototype.emit = function emit(this: Emitter, ...args: unknown[]): boolean {
  const domain = this.domain instanceof Domain ? this.domain : null;
  const type = args[0];
  const shouldEmitError = type === 'error' && this.listenerCount('error') > 0;
  if (shouldEmitError || domain === null || ObjectIs(this, process)) {
    return ReflectApply(eventEmit, this, args) as boolean;
  }
  if (type === 'error') {
    const er = args.length > 1 && args[1] ? args[1] : new ERR_UNHANDLED_ERROR();
    if (typeof er === 'object' && er !== null) {
      const error = er as DomainError;
      error.domainEmitter = this;
      ObjectDefineProperty(error, 'domain', {
        __proto__: null,
        configurable: true,
        enumerable: false,
        value: domain,
        writable: true,
      });
      error.domainThrown = false;
    }
    const savedStack = ArrayPrototypeSlice(stack);
    const savedActive = currentDomain;
    let idx = stack.length - 1;
    while (idx > -1 && currentDomain === stack[idx]) {
      idx--;
    }
    if (idx < 0) {
      stack.length = 0;
    } else {
      ArrayPrototypeSplice(stack, idx + 1);
    }
    activate(stack.length > 0 ? stack[stack.length - 1] : null);
    updateExceptionCapture();
    domain.emit('error', er);
    stack.length = 0;
    for (let i = 0; i < savedStack.length; i++) {
      ArrayPrototypePush(stack, savedStack[i]);
    }
    activate(savedActive);
    updateExceptionCapture();
    return false;
  }
  domain.enter();
  const ret = ReflectApply(eventEmit, this, args) as boolean;
  domain.exit();
  return ret;
};

const domainExports = {
  Domain,
  create,
  createDomain: create,
  _stack: stack,
  get active(): Domain | null | undefined {
    return activeDomain;
  },
};

export {
  Domain,
  create,
  create as createDomain,
  stack as _stack,
};

export default domainExports;
