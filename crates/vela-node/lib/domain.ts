import EventEmitter from 'node:events';
import { codes } from 'node:internal/errors';

const {
  ArrayPrototypeIndexOf,
  ArrayPrototypeLastIndexOf,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ArrayPrototypeSplice,
  ObjectDefineProperty,
  ReflectApply,
} = primordials;

const {
  ERR_UNHANDLED_ERROR,
} = codes;

interface DomainAttachable {
  domain?: Domain | null;
  on?: (event: string, listener: (...args: unknown[]) => void) => unknown;
  removeListener?: (event: string, listener: (...args: unknown[]) => void) => unknown;
}

interface DomainError extends Error {
  domain?: Domain;
  domainEmitter?: unknown;
  domainBound?: unknown;
  domainThrown?: boolean;
}

const stack: Domain[] = [];
let activeDomain: Domain | null = null;

ObjectDefineProperty(process, 'domain', {
  __proto__: null,
  enumerable: true,
  configurable: true,
  get(): Domain | null {
    return activeDomain;
  },
  set(arg: Domain | null): void {
    activeDomain = arg;
  },
});

function updateExceptionCapture(): void {
  // Keep process.domain in sync with the top of stack.
  activeDomain = stack.length > 0 ? stack[stack.length - 1] : null;
}

function attachDomainToError(err: unknown, domain: Domain, thrown: boolean, bound?: unknown): void {
  if (err !== null && (typeof err === 'object' || typeof err === 'function')) {
    const e = err as DomainError;
    if (e.domain === undefined) {
      e.domain = domain;
    }
    e.domainThrown = thrown;
    if (bound !== undefined) {
      e.domainBound = bound;
    }
  }
}

class Domain extends EventEmitter {
  members: DomainAttachable[] = [];
  domain: Domain | null = null;
  _disposed = false;

  constructor() {
    super();
  }

  enter(): void {
    activeDomain = this;
    ArrayPrototypePush(stack, this);
  }

  exit(): void {
    const index = ArrayPrototypeLastIndexOf(stack, this);
    if (index === -1) return;
    ArrayPrototypeSplice(stack, index);
    updateExceptionCapture();
  }

  add(ee: DomainAttachable): void {
    if (!ee || ee.domain === this) return;
    if (ee.domain) {
      ee.domain.remove(ee);
    }
    if (this.domain && ee instanceof Domain) {
      for (let d: Domain | null | undefined = this.domain; d; d = d.domain) {
        if (ee === d) return;
      }
    }
    ee.domain = this;
    ArrayPrototypePush(this.members, ee);
  }

  remove(ee: DomainAttachable): void {
    if (!ee) return;
    ee.domain = null;
    const index = ArrayPrototypeIndexOf(this.members, ee);
    if (index !== -1) {
      ArrayPrototypeSplice(this.members, index, 1);
    }
  }

  run<T>(fn: (...args: unknown[]) => T, ...args: unknown[]): T | undefined {
    this.enter();
    let ret: T | undefined;
    try {
      ret = ReflectApply(fn, this, args);
    } catch (err) {
      attachDomainToError(err, this, true);
      this.exit();
      if (this.listenerCount('error') > 0) {
        this.emit('error', err);
        return undefined;
      }
      throw err;
    }
    this.exit();
    return ret;
  }

  intercept<T>(cb: (...args: unknown[]) => T): (...args: unknown[]) => T | undefined {
    const self = this;
    function intercepted(this: unknown, er: unknown, ...rest: unknown[]): T | undefined {
      if (er) {
        attachDomainToError(er, self, false, cb);
        self.emit('error', er);
        return undefined;
      }
      self.enter();
      let ret: T | undefined;
      try {
        ret = ReflectApply(cb, this, rest);
      } catch (err) {
        attachDomainToError(err, self, true, cb);
        self.exit();
        if (self.listenerCount('error') > 0) {
          self.emit('error', err);
          return undefined;
        }
        throw err;
      }
      self.exit();
      return ret;
    }
    ObjectDefineProperty(intercepted, 'domain', {
      __proto__: null,
      value: this,
      writable: true,
      enumerable: true,
      configurable: true,
    });
    return intercepted;
  }

  bind<T>(cb: (...args: unknown[]) => T): (...args: unknown[]) => T | undefined {
    const self = this;
    function bound(this: unknown, ...args: unknown[]): T | undefined {
      self.enter();
      let ret: T | undefined;
      try {
        ret = ReflectApply(cb, this, args);
      } catch (err) {
        attachDomainToError(err, self, true, cb);
        self.exit();
        if (self.listenerCount('error') > 0) {
          self.emit('error', err);
          return undefined;
        }
        throw err;
      }
      self.exit();
      return ret;
    }
    ObjectDefineProperty(bound, 'domain', {
      __proto__: null,
      value: this,
      writable: true,
      enumerable: true,
      configurable: true,
    });
    return bound;
  }

  dispose(): void {
    if (this._disposed) return;
    this._disposed = true;
    this.emit('dispose');
    const members = ArrayPrototypeSlice(this.members);
    for (let i = 0; i < members.length; i++) {
      this.remove(members[i]);
    }
    this.removeAllListeners();
    this.exit();
  }
}

function create(): Domain {
  return new Domain();
}

void ERR_UNHANDLED_ERROR;

const domainExports = {
  Domain,
  create,
  createDomain: create,
  _stack: stack,
  get active(): Domain | null {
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
