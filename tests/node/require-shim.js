// Vela: put at the top of each of Node's test/common files by the node_suite runner
// (crates/vela/tests/node_suite.rs), which also turns their `require('x')` of a
// built-in module into `__velaRequire('x', () => require('x'))`. Node's helpers need built-in modules Vela has not ported yet; asking
// for one gives a stand-in whose members throw when used, so that only a test that needs
// the module fails, and its error says which. Everything else in test/common is Node's.
// Vela has no `Proxy` yet: Node's common/index.js wraps its exports in one only to reject
// unknown property names, so without it the exports go out unwrapped.
const Proxy = globalThis.Proxy || function VelaNoProxy(target) { return target; };
// Globals Node has and Vela does not yet: common/index.js lists them as known globals
// when it loads. Each stands for itself here only; a test that uses one still fails.
const [AbortController, structuredClone, fetch] =
  ['AbortController', 'structuredClone', 'fetch'].map((name) =>
    globalThis[name] || function notInVela() { throw new Error(`vela: ${name} is not implemented yet`); });
const __velaRequire = (function makeVelaRequire() {
  // What a stand-in gives without failing: values that only describe the process.
  const known = {
    worker_threads: { isMainThread: true, threadId: 0, parentPort: null, workerData: null },
    // Node's default (lib/net.js), read when common/index.js loads.
    net: (() => {
      let attemptTimeout = 250;
      return {
        getDefaultAutoSelectFamilyAttemptTimeout: () => attemptTimeout,
        setDefaultAutoSelectFamilyAttemptTimeout: (value) => { attemptTimeout = value; },
      };
    })(),
  };
  function standIn(name) {
    const values = known[name] || {};
    const missing = (member) => function notPorted() {
      throw new Error(`vela: node:${name} is not ported yet (${member})`);
    };
    if (!globalThis.Proxy) {
      return values;
    }
    return new Proxy(values, {
      get(target, member) {
        if (Object.prototype.hasOwnProperty.call(target, member)) return target[member];
        if (typeof member === 'symbol' || member === '__esModule' || member === 'then') return undefined;
        return missing(member);
      },
    });
  }
  return function velaRequire(id, load) {
    try {
      return load();
    } catch {
      return standIn(id.replace(/^node:/, ''));
    }
  };
})();
