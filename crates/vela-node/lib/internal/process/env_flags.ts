// Ported from Node.js v26.12.1, lib/internal/process/per_thread.js `buildAllowedFlags` (MIT: see
// crates/vela-node/LICENSE). Vela's options are not Node's C++ table, so the names Node 26.12.1
// derives from it are listed here.

const {
  ArrayPrototypeForEach,
  ArrayPrototypeIncludes,
  ArrayPrototypeMap,
  FunctionPrototypeCall,
  ObjectDefineProperty,
  ObjectFreeze,
  RegExpPrototypeExec,
  SafeArrayIterator,
  SetPrototypeEntries,
  SetPrototypeValues,
  StringPrototypeReplace,
  SymbolIterator,
  Set,
} = primordials;

const names: string[] = [
  '--node-memory-debug', '--bench-warmup', '--perf-basic-prof-only-functions', '--cpu-prof', '--no-cpu-prof',
  '--max-heap-size', '--watch-path', '--experimental-eventsource', '--no-experimental-eventsource',
  '--perf-prof-unwinding-info', '--experimental-shadow-realm', '--no-experimental-shadow-realm', '--perf-basic-prof',
  '--heap-prof-interval', '--allow-ffi', '--no-allow-ffi', '--warnings', '--no-warnings', '--trace-env-native-stack',
  '--no-trace-env-native-stack', '--experimental-modules', '--experimental-package-map', '--perf-prof',
  '--test-shard', '--report-exclude-env', '--no-report-exclude-env', '--test-global-setup', '--redirect-warnings',
  '--tls-min-v1.2', '--no-tls-min-v1.2', '--tls-min-v1.1', '--no-tls-min-v1.1',
  '--disallow-code-generation-from-strings', '--tls-max-v1.2', '--no-tls-max-v1.2', '--preserve-symlinks-main',
  '--no-preserve-symlinks-main', '--enable-etw-stack-walking', '--watch-kill-signal', '--unhandled-rejections',
  '--trace-require-module', '--inspect-wait', '--no-inspect-wait', '--entry-url', '--no-entry-url',
  '--test-coverage-include-all', '--no-test-coverage-include-all', '--strip-types', '--no-strip-types',
  '--trace-exit', '--no-trace-exit', '--throw-deprecation', '--no-throw-deprecation', '--report-on-signal',
  '--no-report-on-signal', '--test-randomize', '--no-test-randomize', '--test-coverage-exclude',
  '--abort-on-uncaught-exception', '--inspect-publish-uid', '--test-reporter-destination', '--test-reporter',
  '--require', '--experimental-report', '--bench-reporter', '--test-only', '--no-test-only', '--test-skip-pattern',
  '--tls-keylog', '--bench-isolation', '--bench-reporter-destination', '--experimental-require-module',
  '--no-experimental-require-module', '--verify-base-objects', '--no-verify-base-objects',
  '--interpreted-frames-native-stack', '--heap-prof', '--no-heap-prof', '--heap-prof-name', '--report-compact',
  '--no-report-compact', '--cpu-prof-dir', '--max-http-header-size', '--trace-env-js-stack',
  '--no-trace-env-js-stack', '--use-system-ca', '--no-use-system-ca', '--stack-trace-limit', '--preserve-symlinks',
  '--no-preserve-symlinks', '--permission-audit', '--no-permission-audit', '--use-env-proxy', '--no-use-env-proxy',
  '--test-coverage-lines', '--experimental-websocket', '--no-experimental-websocket',
  '--force-node-api-uncaught-exceptions-policy', '--no-force-node-api-uncaught-exceptions-policy',
  '--insecure-http-parser', '--no-insecure-http-parser', '--tls-min-v1.3', '--no-tls-min-v1.3', '--trace-tls',
  '--no-trace-tls', '--expose-gc', '--experimental-loader', '--http-parser', '--allow-openssl-store',
  '--no-allow-openssl-store', '--test-isolation', '--inspect-port', '--disable-wasm-trap-handler',
  '--no-disable-wasm-trap-handler', '--experimental-top-level-await', '--heapsnapshot-near-heap-limit',
  '--report-exclude-network', '--no-report-exclude-network', '--tls-max-v1.3', '--no-tls-max-v1.3',
  '--async-context-frame', '--no-async-context-frame', '--watch', '--no-watch',
  '--experimental-wasi-unstable-preview1', '--cpu-prof-name', '--experimental-vm-modules',
  '--no-experimental-vm-modules', '--test-coverage-functions', '--experimental-print-required-tla',
  '--no-experimental-print-required-tla', '--experimental-repl-await', '--no-experimental-repl-await',
  '--trace-uncaught', '--no-trace-uncaught', '--allow-worker', '--no-allow-worker', '--trace-sigint',
  '--no-trace-sigint', '--test-coverage-include', '--allow-child-process', '--no-allow-child-process',
  '--track-heap-objects', '--no-track-heap-objects', '--disable-proto', '--trace-env', '--no-trace-env',
  '--frozen-intrinsics', '--no-frozen-intrinsics', '--allow-wasi', '--no-allow-wasi', '--experimental-dtls',
  '--experimental-abortcontroller', '--allow-fs-read', '--experimental-import-text', '--no-experimental-import-text',
  '--allow-net', '--no-allow-net', '--permission', '--no-permission', '--experimental-import-meta-resolve',
  '--no-experimental-import-meta-resolve', '--localstorage-file', '--test-coverage-branches', '--disable-sigusr1',
  '--no-disable-sigusr1', '--deprecation', '--no-deprecation', '--experimental-wasm-modules', '--cpu-prof-interval',
  '--bench-name-pattern', '--addons', '--no-addons', '--trace-sync-io', '--no-trace-sync-io',
  '--experimental-json-modules', '--allow-inspector', '--no-allow-inspector', '--trace-promises',
  '--no-trace-promises', '--global-search-paths', '--no-global-search-paths', '--require-module',
  '--no-require-module', '--experimental-webstorage', '--no-experimental-webstorage', '--experimental-web-worker',
  '--no-experimental-web-worker', '--experimental-bench', '--no-experimental-bench', '--disable-warning',
  '--experimental-vfs', '--no-experimental-vfs', '--dns-result-order', '--jitless', '--experimental-sqlite',
  '--no-experimental-sqlite', '--inspect', '--no-inspect', '--heapsnapshot-signal', '--experimental-ffi',
  '--no-experimental-ffi', '--report-signal', '--test-random-seed', '--experimental-fetch', '--bench-samples',
  '--experimental-global-customevent', '--network-family-autoselection', '--no-network-family-autoselection',
  '--max-old-space-size', '--experimental-quic', '--inspect-brk', '--no-inspect-brk', '--test-name-pattern',
  '--experimental-addon-modules', '--no-experimental-addon-modules', '--openssl-legacy-provider',
  '--no-openssl-legacy-provider', '--use-largepages', '--experimental-detect-module',
  '--no-experimental-detect-module', '--max-semi-space-size', '--network-family-autoselection-attempt-timeout',
  '--allow-fs-write', '--extra-info-on-fatal-exception', '--no-extra-info-on-fatal-exception',
  '--enable-fips-indicator-events', '--no-enable-fips-indicator-events', '--secure-heap-min', '--diagnostic-dir',
  '--title', '--experimental-global-navigator', '--no-experimental-global-navigator', '--napi-modules', '--import',
  '--force-context-aware', '--no-force-context-aware', '--enable-fips', '--no-enable-fips', '--watch-preserve-output',
  '--no-watch-preserve-output', '--zero-fill-buffers', '--no-zero-fill-buffers', '--report-dir', '--use-bundled-ca',
  '--no-use-bundled-ca', '--enable-source-maps', '--no-enable-source-maps', '--use-openssl-ca', '--no-use-openssl-ca',
  '--openssl-config', '--icu-data-dir', '--experimental-specifier-resolution', '--v8-pool-size',
  '--report-on-fatalerror', '--no-report-on-fatalerror', '--secure-heap', '--test-rerun-failures',
  '--experimental-stream-iter', '--no-experimental-stream-iter', '--trace-deprecation', '--no-trace-deprecation',
  '--trace-warnings', '--no-trace-warnings', '--force-async-hooks-checks', '--no-force-async-hooks-checks',
  '--tls-min-v1.0', '--no-tls-min-v1.0', '--pending-deprecation', '--no-pending-deprecation', '--allow-fs-vfs',
  '--no-allow-fs-vfs', '--max-old-space-size-percentage', '--experimental-global-webcrypto', '--force-fips',
  '--no-force-fips', '--report-filename', '--report-uncaught-exception', '--no-report-uncaught-exception',
  '--tls-cipher-list', '--node-snapshot', '--no-node-snapshot', '--debug-arraybuffer-allocations',
  '--no-debug-arraybuffer-allocations', '--trace-event-file-pattern', '--conditions', '--allow-addons',
  '--no-allow-addons', '--worker-snapshot', '--no-worker-snapshot', '--openssl-shared-config',
  '--no-openssl-shared-config', '--input-type', '--heap-prof-dir', '--experimental-worker',
  '--trace-event-categories', '--snapshot-blob', '--debug-port', '--experimental-strip-types', '-r', '--loader',
  '--es-module-specifier-resolution', '--experimental-test-isolation', '--prof-process', '--webstorage', '-C',
  '--enable-network-family-autoselection', '--report-directory', '--trace-events-enabled',
];

const leadingDashesRegex = /^--?/;
const replaceUnderscoresRegex = /_/g;
const trailingValuesRegex = /=.*$/;

function buildAllowedFlags(): Set<string> {
  // For flags that come without their leading dashes.
  const bare = ArrayPrototypeMap(names, (flag: string) => StringPrototypeReplace(flag, leadingDashesRegex, ''));

  class NodeEnvironmentFlagsSet extends Set<string> {
    #listed: Set<string> | undefined;

    constructor() {
      super();
    }

    add(): this {
      // No-op, `Set` API compatible
      return this;
    }

    delete(): boolean {
      // No-op, `Set` API compatible
      return false;
    }

    clear(): void {
      // No-op, `Set` API compatible
    }

    has(key: unknown): boolean {
      // True for the permutations of a flag: with or without its dashes, underscores for dashes,
      // and, with dashes, whatever follows a `=`.
      if (typeof key !== 'string') return false;
      const flag = StringPrototypeReplace(key, replaceUnderscoresRegex, '-');
      if (RegExpPrototypeExec(leadingDashesRegex, flag) !== null) {
        return ArrayPrototypeIncludes(names, StringPrototypeReplace(flag, trailingValuesRegex, ''));
      }
      return ArrayPrototypeIncludes(bare, flag);
    }

    entries() {
      this.#listed ??= new Set(new SafeArrayIterator(names));
      return SetPrototypeEntries(this.#listed);
    }

    forEach(callback: (value: string, key: string, set: Set<string>) => void, thisArg: unknown = undefined): void {
      ArrayPrototypeForEach(names, (name: string) => FunctionPrototypeCall(callback, thisArg, name, name, this));
    }

    get size(): number {
      return names.length;
    }

    values() {
      this.#listed ??= new Set(new SafeArrayIterator(names));
      return SetPrototypeValues(this.#listed);
    }
  }
  const values = NodeEnvironmentFlagsSet.prototype.values;
  ObjectDefineProperty(NodeEnvironmentFlagsSet.prototype, SymbolIterator, { __proto__: null, value: values } as PropertyDescriptor);
  ObjectDefineProperty(NodeEnvironmentFlagsSet.prototype, 'keys', { __proto__: null, value: values } as PropertyDescriptor);

  ObjectFreeze(NodeEnvironmentFlagsSet.prototype.constructor);
  ObjectFreeze(NodeEnvironmentFlagsSet.prototype);

  return ObjectFreeze(new NodeEnvironmentFlagsSet());
}

export { buildAllowedFlags };
