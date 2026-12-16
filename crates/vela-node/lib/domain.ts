// Ported from Node.js v26.12.1, lib/domain.js (MIT: see crates/vela-node/LICENSE).
// EventEmitter reports `'error'` to the domain it was created in. Timers and
// `nextTick` callbacks scheduled inside a domain run there, and a throw is the
// domain's `'error'` event.

import { createHook } from 'node:async_hooks';
import EventEmitter, { type EventEmitter as Emitter } from 'node:events';
import { codes } from 'node:internal/errors';

const {
  ArrayPrototypeEvery,
  ArrayPrototypeIndexOf,
  ArrayPrototypeLastIndexOf,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ArrayPrototypeSplice,
  FunctionPrototypeCall,
  ObjectDefineProperty,
  ReflectApply,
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

function setUncaughtExceptionCaptureCallback(fn: ((err: unknown) => void) | null): void {
  const set: unknown = Reflect.get(process, 'setUncaughtExceptionCaptureCallback');
  if (typeof set === 'function') ReflectApply(set, process, [fn]);
}

const stack: Domain[] = [];
let activeDomain: Domain | null | undefined = null;

ObjectDefineProperty(process, 'domain', {
  __proto__: null,
  enumerable: true,
  configurable: true,
  get(): Domain | null | undefined {
    return activeDomain;
  },
  set(arg: Domain | null | undefined): void {
    activeDomain = arg;
  },
});

function updateExceptionCapture(): void {
  setUncaughtExceptionCaptureCallback(null);
  if (ArrayPrototypeEvery(stack, (domain: Domain) => domain.listenerCount('error') === 0)) {
    return;
  }
  setUncaughtExceptionCaptureCallback((er: unknown) => {
    if (activeDomain !== null) {
      activeDomain._errorHandler(er);
    }
  });
}

function domainUncaughtExceptionClear(): void {
  stack.length = 0;
  activeDomain = null;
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

  enter(): void {
    activeDomain = this;
    ArrayPrototypePush(stack, this);
    updateExceptionCapture();
  }

  exit(): void {
    const index = ArrayPrototypeLastIndexOf(stack, this);
    if (index === -1) return;
    ArrayPrototypeSplice(stack, index);
    // Node's `exit` leaves no domain as `undefined`. The emit path's temporary
    // clear uses `null`, which tests distinguish from this.
    activeDomain = stack.length === 0 ? undefined : stack[stack.length - 1];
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
          activeDomain = stack[stack.length - 1];
          caught = activeDomain._errorHandler(er2);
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

// Timers keep the original `setTimeout` function (tests record that value). The
// async-hook capture in `async_hooks` enters `process.domain` around a timer that was
// scheduled inside one. An empty hook is enough to install that capture.
createHook({}).enable();

const origNextTick = process.nextTick.bind(process);
process.nextTick = function nextTick(callback, ...args) {
  const domain = activeDomain;
  if (domain != null && typeof callback === 'function') {
    const wrapped: typeof callback = function(this: unknown, ...inner: unknown[]) {
      domain.enter();
      try {
        const ret = ReflectApply(callback, this, inner);
        domain.exit();
        return ret;
      } catch (err) {
        // The innermost domain entered when it threw, as for any uncaught throw: an
        // emitter's own, when the callback emitted in one.
        if (!(activeDomain ?? domain)._errorHandler(err)) throw err;
        return undefined;
      }
    } as typeof callback;
    origNextTick(wrapped, ...args);
    return;
  }
  origNextTick(callback, ...args);
};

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
  if (activeDomain !== null && !(this instanceof Domain)) {
    this.domain = activeDomain;
  }
  FunctionPrototypeCall(eventInit, this, opts);
};

const eventEmit = EventEmitter.prototype.emit;
EventEmitter.prototype.emit = function emit(this: Emitter, ...args: unknown[]): boolean {
  const domain = this.domain instanceof Domain ? this.domain : null;
  const type = args[0];
  const shouldEmitError = type === 'error' && this.listenerCount('error') > 0;
  if (shouldEmitError || domain === null || Object.is(this, process)) {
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
    const savedActive = activeDomain;
    let idx = stack.length - 1;
    while (idx > -1 && activeDomain === stack[idx]) {
      idx--;
    }
    if (idx < 0) {
      stack.length = 0;
    } else {
      ArrayPrototypeSplice(stack, idx + 1);
    }
    activeDomain = stack.length > 0 ? stack[stack.length - 1] : null;
    updateExceptionCapture();
    domain.emit('error', er);
    stack.length = 0;
    for (let i = 0; i < savedStack.length; i++) {
      ArrayPrototypePush(stack, savedStack[i]);
    }
    activeDomain = savedActive;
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
