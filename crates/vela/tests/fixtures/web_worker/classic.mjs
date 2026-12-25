var declared = 1;
const names = ['self', 'name', 'importScripts', 'postMessage', 'close', 'location', 'navigator', 'onmessage', 'DedicatedWorkerGlobalScope'];
const proto = Object.getPrototypeOf(Object.getPrototypeOf(globalThis));
const illegal = (make) => { try { make(); } catch (e) { return e.code; } };
postMessage({
  thisIsGlobal: this === globalThis && self === this,
  declared: globalThis.declared,
  require: typeof require,
  name,
  has: names.map((n) => [n, n in self, Object.hasOwn(self, n)].join()),
  scope: [proto.constructor.name, Object.prototype.toString.call(self), self instanceof WorkerGlobalScope, self instanceof EventTarget],
  location: [location.protocol, location.pathname.split('/').pop(), String(location) === location.href],
  navigator: [navigator.constructor.name, navigator.onLine, navigator.product],
  illegal: [() => new WorkerLocation(), () => new WorkerNavigator(), () => new DedicatedWorkerGlobalScope()].map(illegal),
});
