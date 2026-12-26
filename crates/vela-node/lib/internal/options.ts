// After Node.js v26.12.1, lib/internal/options.js (MIT: see crates/vela-node/LICENSE).
// Overlay the parsed CLI flags on the defaults from getCLIOptionsValues().
import { nodeOptions } from 'vela:node/process';

const {
  ArrayPrototypePush,
  ObjectFreeze,
  SafeMap,
  StringPrototypeSlice,
  StringPrototypeStartsWith,
  Number,
} = primordials;

/** An option's value: a flag, a number, a string, or a list (`--import`, ...). */
type OptionValue = boolean | number | string | string[] | null;

const defaults: [name: string, value: OptionValue][] = [
  ['--abort-on-uncaught-exception', false],
  ['--addons', true],
  ['--allow-addons', false],
  ['--allow-child-process', false],
  ['--allow-ffi', false],
  ['--allow-fs-read', []],
  ['--allow-fs-vfs', false],
  ['--allow-fs-write', []],
  ['--allow-inspector', false],
  ['--allow-net', false],
  ['--allow-openssl-store', false],
  ['--allow-wasi', false],
  ['--allow-worker', false],
  ['--async-context-frame', true],
  ['--bench', false],
  ['--bench-isolation', 'process'],
  ['--bench-name-pattern', ''],
  ['--bench-reporter', []],
  ['--bench-reporter-destination', []],
  ['--bench-samples', 0],
  ['--bench-warmup', 0],
  ['--build-snapshot', false],
  ['--build-snapshot-config', ''],
  ['--check', false],
  ['--completion-bash', false],
  ['--conditions', []],
  ['--config-file', ''],
  ['--cpu-prof', false],
  ['--cpu-prof-dir', ''],
  ['--cpu-prof-interval', 1000],
  ['--cpu-prof-name', ''],
  ['--debug', false],
  ['--debug-arraybuffer-allocations', false],
  ['--debug-brk', false],
  ['--deprecation', true],
  ['--diagnostic-dir', ''],
  ['--disable-proto', ''],
  ['--disable-sigusr1', false],
  ['--disable-warning', []],
  ['--disable-wasm-trap-handler', false],
  ['--dns-result-order', ''],
  ['--enable-fips', false],
  ['--enable-source-maps', false],
  ['--entry-url', false],
  ['--env-file', ''],
  // Vela's: how an uncaught error is reported.
  ['--errors', ''],
  ['--env-file-if-exists', ''],
  ['--experimental-addon-modules', false],
  ['--experimental-async-context-frame', false],
  ['--experimental-bench', false],
  ['--experimental-default-config-file', false],
  ['--experimental-default-type', ''],
  ['--experimental-detect-module', true],
  ['--experimental-eventsource', false],
  ['--experimental-fetch', true],
  ['--experimental-global-customevent', true],
  ['--experimental-global-navigator', true],
  ['--experimental-global-webcrypto', true],
  ['--experimental-import-meta-resolve', false],
  ['--experimental-import-text', false],
  ['--experimental-inspector-network-resource', false],
  ['--experimental-loader', []],
  ['--experimental-network-inspection', false],
  ['--experimental-package-map', ''],
  ['--experimental-print-required-tla', false],
  ['--experimental-repl-await', true],
  ['--experimental-require-module', true],
  ['--experimental-sea-config', ''],
  ['--experimental-shadow-realm', false],
  ['--experimental-sqlite', true],
  ['--experimental-stream-iter', false],
  ['--experimental-vfs', false],
  ['--experimental-strip-types', true],
  ['--experimental-test-coverage', false],
  ['--experimental-test-isolation', 'process'],
  ['--experimental-test-module-mocks', false],
  ['--experimental-test-tag-filter', []],
  ['--experimental-transform-types', false],
  ['--experimental-vm-modules', false],
  ['--experimental-wasm-modules', true],
  ['--experimental-websocket', true],
  ['--experimental-webstorage', true],
  ['--experimental-worker-inspection', false],
  ['--expose-internals', false],
  ['--extra-info-on-fatal-exception', true],
  ['--force-async-hooks-checks', true],
  ['--force-context-aware', false],
  ['--force-fips', false],
  ['--force-node-api-uncaught-exceptions-policy', false],
  ['--frozen-intrinsics', false],
  ['--global-search-paths', true],
  ['--heap-prof', false],
  ['--heap-prof-dir', ''],
  ['--heap-prof-interval', 524288],
  ['--heap-prof-name', ''],
  ['--heapsnapshot-near-heap-limit', 0],
  ['--heapsnapshot-signal', ''],
  ['--help', false],
  ['--icu-data-dir', ''],
  ['--import', []],
  ['--input-type', ''],
  ['--insecure-http-parser', false],
  ['--inspect', false],
  ['--inspect-brk', false],
  ['--inspect-brk-node', false],
  ['--inspect-publish-uid', 'stderr,http'],
  ['--inspect-wait', false],
  ['--interactive', false],
  ['--jitless', false],
  ['--localstorage-file', ''],
  ['--max-http-header-size', 16384],
  ['--max-old-space-size-percentage', ''],
  ['--network-family-autoselection', true],
  ['--network-family-autoselection-attempt-timeout', 500],
  ['--no-addons', false],
  ['--no-allow-addons', true],
  ['--no-allow-child-process', true],
  ['--no-allow-ffi', true],
  ['--no-allow-fs-vfs', true],
  ['--no-allow-inspector', true],
  ['--no-allow-net', true],
  ['--no-allow-openssl-store', true],
  ['--no-allow-wasi', true],
  ['--no-allow-worker', true],
  ['--no-async-context-frame', false],
  ['--no-bench', true],
  ['--no-build-snapshot', true],
  ['--no-check', true],
  ['--no-completion-bash', true],
  ['--no-cpu-prof', true],
  ['--no-debug', true],
  ['--no-debug-arraybuffer-allocations', true],
  ['--no-debug-brk', true],
  ['--no-deprecation', false],
  ['--no-disable-sigusr1', true],
  ['--no-disable-wasm-trap-handler', true],
  ['--no-enable-fips', true],
  ['--no-enable-source-maps', true],
  ['--no-entry-url', true],
  ['--no-experimental-addon-modules', true],
  ['--no-experimental-async-context-frame', true],
  ['--no-experimental-bench', true],
  ['--no-experimental-default-config-file', true],
  ['--no-experimental-detect-module', false],
  ['--no-experimental-eventsource', true],
  ['--no-experimental-fetch', false],
  ['--no-experimental-global-customevent', false],
  ['--no-experimental-global-navigator', false],
  ['--no-experimental-global-webcrypto', false],
  ['--no-experimental-import-meta-resolve', true],
  ['--no-experimental-import-text', true],
  ['--no-experimental-inspector-network-resource', true],
  ['--no-experimental-network-inspection', true],
  ['--no-experimental-print-required-tla', true],
  ['--no-experimental-repl-await', false],
  ['--no-experimental-require-module', false],
  ['--no-experimental-shadow-realm', true],
  ['--no-experimental-sqlite', false],
  ['--no-experimental-stream-iter', true],
  ['--no-experimental-vfs', true],
  ['--no-experimental-strip-types', false],
  ['--no-experimental-test-coverage', true],
  ['--no-experimental-test-module-mocks', true],
  ['--no-experimental-transform-types', true],
  ['--no-experimental-vm-modules', true],
  ['--no-experimental-websocket', false],
  ['--no-experimental-webstorage', false],
  ['--no-experimental-worker-inspection', true],
  ['--no-expose-internals', true],
  ['--no-extra-info-on-fatal-exception', false],
  ['--no-force-async-hooks-checks', false],
  ['--no-force-context-aware', true],
  ['--no-force-fips', true],
  ['--no-force-node-api-uncaught-exceptions-policy', true],
  ['--no-frozen-intrinsics', true],
  ['--no-global-search-paths', false],
  ['--no-heap-prof', true],
  ['--no-help', true],
  ['--no-insecure-http-parser', true],
  ['--no-inspect', true],
  ['--no-inspect-brk', true],
  ['--no-inspect-brk-node', true],
  ['--no-inspect-wait', true],
  ['--no-interactive', true],
  ['--no-network-family-autoselection', false],
  ['--no-node-snapshot', false],
  ['--no-openssl-legacy-provider', true],
  ['--no-openssl-shared-config', true],
  ['--no-pending-deprecation', true],
  ['--no-permission', true],
  ['--no-permission-audit', true],
  ['--no-preserve-symlinks', true],
  ['--no-preserve-symlinks-main', true],
  ['--no-print', true],
  ['--no-prof-process', true],
  ['--no-report-compact', true],
  ['--no-report-exclude-env', true],
  ['--no-report-exclude-network', true],
  ['--no-report-on-fatalerror', true],
  ['--no-report-on-signal', true],
  ['--no-report-uncaught-exception', true],
  ['--no-require-module', false],
  ['--no-test', true],
  ['--no-test-force-exit', true],
  ['--no-test-only', true],
  ['--no-test-udp-no-try-send', true],
  ['--no-test-update-snapshots', true],
  ['--no-throw-deprecation', true],
  ['--no-tls-max-v1.2', true],
  ['--no-tls-max-v1.3', true],
  ['--no-tls-min-v1.0', true],
  ['--no-tls-min-v1.1', true],
  ['--no-tls-min-v1.2', true],
  ['--no-tls-min-v1.3', true],
  ['--no-trace-atomics-wait', true],
  ['--no-trace-deprecation', true],
  ['--no-trace-env', true],
  ['--no-trace-env-js-stack', true],
  ['--no-trace-env-native-stack', true],
  ['--no-trace-exit', true],
  ['--no-trace-promises', true],
  ['--no-trace-sigint', true],
  ['--no-trace-sync-io', true],
  ['--no-trace-tls', true],
  ['--no-trace-uncaught', true],
  ['--no-trace-warnings', true],
  ['--no-track-heap-objects', true],
  ['--no-use-bundled-ca', true],
  ['--no-use-env-proxy', true],
  ['--no-use-openssl-ca', true],
  ['--no-use-system-ca', true],
  ['--no-v8-options', true],
  ['--no-verify-base-objects', true],
  ['--no-version', true],
  ['--no-warnings', false],
  ['--no-watch', true],
  ['--no-watch-preserve-output', true],
  ['--no-zero-fill-buffers', true],
  ['--node-snapshot', true],
  ['--nohas_env_file_string]', true],
  ['--nohas_eval_string]', false],
  ['--nossl_openssl_cert_store]', true],
  ['--openssl-config', ''],
  ['--openssl-legacy-provider', false],
  ['--openssl-shared-config', false],
  ['--pending-deprecation', false],
  ['--permission', false],
  ['--permission-audit', false],
  ['--preserve-symlinks', false],
  ['--preserve-symlinks-main', false],
  ['--print', false],
  ['--process-timeout', ''],
  ['--prof-process', false],
  ['--redirect-warnings', ''],
  ['--report-compact', false],
  ['--report-dir', ''],
  ['--report-exclude-env', false],
  ['--report-exclude-network', false],
  ['--report-filename', ''],
  ['--report-on-fatalerror', false],
  ['--report-on-process-timeout', false],
  ['--report-on-signal', false],
  ['--report-signal', 'SIGUSR2'],
  ['--report-uncaught-exception', false],
  ['--require', []],
  ['--require-module', true],
  ['--run', ''],
  ['--secure-heap', 0],
  ['--secure-heap-min', 2],
  ['--security-revert', []],
  ['--snapshot-blob', ''],
  ['--stack-trace-limit', 10],
  ['--strip-types', true],
  ['--test', false],
  ['--test-concurrency', 0],
  ['--test-coverage-branches', 0],
  ['--test-coverage-exclude', []],
  ['--test-coverage-functions', 0],
  ['--test-coverage-include', []],
  ['--test-coverage-include-all', false],
  ['--test-coverage-lines', 0],
  ['--test-force-exit', false],
  ['--test-global-setup', ''],
  ['--test-isolation', 'process'],
  ['--test-name-pattern', []],
  ['--test-only', false],
  ['--test-random-seed', 0],
  ['--test-randomize', false],
  ['--test-reporter', []],
  ['--test-reporter-destination', []],
  ['--test-rerun-failures', ''],
  ['--test-shard', ''],
  ['--test-skip-pattern', []],
  ['--test-timeout', 0],
  ['--test-udp-no-try-send', false],
  ['--test-update-snapshots', false],
  ['--throw-deprecation', false],
  ['--title', ''],
  ['--tls-cipher-list', 'TLS_AES_256_GCM_SHA384:TLS_CHACHA20_POLY1305_SHA256:TLS_AES_128_GCM_SHA256:ECDHE-RSA-AES128-GCM-SHA256:ECDHE-ECDSA-AES128-GCM-SHA256:ECDHE-RSA-AES256-GCM-SHA384:ECDHE-ECDSA-AES256-GCM-SHA384:DHE-RSA-AES128-GCM-SHA256:ECDHE-RSA-AES128-SHA256:DHE-RSA-AES128-SHA256:ECDHE-RSA-AES256-SHA384:DHE-RSA-AES256-SHA384:ECDHE-RSA-AES256-SHA256:DHE-RSA-AES256-SHA256:HIGH:!aNULL:!eNULL:!EXPORT:!DES:!RC4:!MD5:!PSK:!SRP:!CAMELLIA'],
  ['--tls-keylog', ''],
  ['--tls-max-v1.2', false],
  ['--tls-max-v1.3', false],
  ['--tls-min-v1.0', false],
  ['--tls-min-v1.1', false],
  ['--tls-min-v1.2', false],
  ['--tls-min-v1.3', false],
  ['--trace-atomics-wait', false],
  ['--trace-deprecation', false],
  ['--trace-env', false],
  ['--trace-env-js-stack', false],
  ['--trace-env-native-stack', false],
  ['--trace-event-categories', ''],
  ['--trace-event-file-pattern', 'node_trace.${rotation}.log'],
  ['--trace-exit', false],
  ['--trace-promises', false],
  ['--trace-require-module', ''],
  ['--trace-sigint', false],
  ['--trace-sync-io', false],
  ['--trace-tls', false],
  ['--trace-uncaught', false],
  ['--trace-warnings', false],
  ['--track-heap-objects', false],
  ['--unhandled-rejections', ''],
  ['--use-bundled-ca', false],
  ['--use-env-proxy', false],
  ['--use-largepages', 'off'],
  ['--use-openssl-ca', false],
  ['--use-system-ca', false],
  ['--v8-options', false],
  ['--v8-pool-size', 4],
  ['--verify-base-objects', false],
  ['--version', false],
  ['--warnings', true],
  ['--watch', false],
  ['--watch-kill-signal', 'SIGTERM'],
  ['--watch-path', []],
  ['--watch-preserve-output', false],
  ['--zero-fill-buffers', false],
  ['[has_env_file_string]', false],
  ['--vela-eval-name', ''],
  ['--vela-embedded', false],
  ['--vela-eval-script', false],
  ['[has_bench_samples]', false],
  ['[has_bench_warmup]', false],
  ['[has_eval_string]', true],
  ['[has_test_random_seed]', false],
  ['[ssl_openssl_cert_store]', false],
];

let optionsDict: Map<string, OptionValue> | undefined;

function getCLIOptionsFromBinding(): Map<string, OptionValue> {
  if (optionsDict !== undefined) return optionsDict;
  const options = new SafeMap(defaults);
  const pairs = nodeOptions();
  let sawSystemCa = false;
  for (let i = 0; i < pairs.length; i += 2) {
    const name = pairs[i];
    const value = pairs[i + 1];
    if (name === '--use-system-ca') sawSystemCa = true;
    const current = options.get(name);
    if (current !== null && typeof current === 'object') {
      options.set(name, [...current, value]);
    } else if (typeof current === 'string') {
      options.set(name, value);
    } else if (typeof current === 'number' || name === '--stack-trace-limit' || name === '--max-http-header-size') {
      options.set(name, Number(value));
      if (name === '--test-random-seed') options.set('[has_test_random_seed]', true);
      if (name === '--bench-samples') options.set('[has_bench_samples]', true);
      if (name === '--bench-warmup') options.set('[has_bench_warmup]', true);
    } else {
      options.set(name, value === 'true');
      options.set('--no-' + name.slice(2), value !== 'true');
    }
  }
  // Node's HandleEnvOptions: NODE_USE_SYSTEM_CA=1 turns the flag on unless the CLI set it.
  if (!sawSystemCa && process.env.NODE_USE_SYSTEM_CA === '1') {
    options.set('--use-system-ca', true);
    options.set('--no-use-system-ca', false);
  }
  optionsDict = options;
  return options;
}

function refreshOptions(): void {
  optionsDict = undefined;
}

function getOptionValue(optionName: string): OptionValue | undefined {
  const value = getCLIOptionsFromBinding().get(optionName);
  // A list is Node's `std::vector`, made anew on each read.
  return typeof value === 'object' && value !== null ? [...value] : value;
}

/**
 * Node's `GetOptionsAsFlags` (src/node_options.cc): the options that differ from their
 * defaults, spelled as arguments. Those that say what the main program is are left out.
 */
function getOptionsAsFlagsFromBinding(): string[] {
  const options = getCLIOptionsFromBinding();
  const flags: string[] = [];
  for (let i = 0; i < defaults.length; i++) {
    const name = defaults[i][0];
    const initial = defaults[i][1];
    const value = options.get(name);
    if (StringPrototypeStartsWith(name, '[') || StringPrototypeStartsWith(name, '--vela-') ||
        StringPrototypeStartsWith(name, '--no') || name === '--print' || name === '--interactive' ||
        name === '--input-type') {
      continue;
    }
    if (typeof value === 'boolean') {
      if (value !== initial) ArrayPrototypePush(flags, value ? name : `--no-${StringPrototypeSlice(name, 2)}`);
    } else if (typeof value === 'object' && value !== null) {
      for (let j = 0; j < value.length; j++) ArrayPrototypePush(flags, `${name}=${value[j]}`);
    } else if (value !== initial && value !== undefined) {
      ArrayPrototypePush(flags, `${name}=${value}`);
    }
  }
  return flags;
}

const shortOptions = new SafeMap<string, string>([
  ['--experimental-config-file', '--config-file'],
  ['--loader', '--experimental-loader'],
  ['-C', '--conditions'],
  ['-r', '--require'],
]);

/** Whether option `name`, one of Node's own, takes a value. */
function optionNeedsValue(name: string): boolean {
  const options = getCLIOptionsFromBinding();
  let value = options.get(shortOptions.get(name) ?? name);
  if (value === undefined && StringPrototypeStartsWith(name, '--no-')) {
    value = options.get(`--${StringPrototypeSlice(name, 5)}`);
  }
  return value !== undefined && typeof value !== 'boolean';
}

/** Node's `getEmbedderOptions`: what the embedder (Vela) set: Node's own defaults. */
const embedderOptions = ObjectFreeze({
  __proto__: null,
  shouldNotRegisterESMLoader: false,
  noGlobalSearchPaths: false,
  noBrowserGlobals: false,
  hasEmbedderPreload: false,
});

function getEmbedderOptions(): typeof embedderOptions {
  return embedderOptions;
}

let warnOnAllowUnauthorized = true;

function getAllowUnauthorized(): boolean {
  const allowUnauthorized = process.env.NODE_TLS_REJECT_UNAUTHORIZED === '0';

  if (allowUnauthorized && warnOnAllowUnauthorized) {
    warnOnAllowUnauthorized = false;
    process.emitWarning(
      'Setting the NODE_TLS_REJECT_UNAUTHORIZED ' +
      'environment variable to \'0\' makes TLS connections ' +
      'and HTTPS requests insecure by disabling ' +
      'certificate verification.');
  }
  return allowUnauthorized;
}

export default {
  getOptionValue,
  getOptionsAsFlagsFromBinding,
  getAllowUnauthorized,
  getEmbedderOptions,
  optionNeedsValue,
  refreshOptions,
};
export {
  optionNeedsValue,
  getOptionValue,
  getOptionsAsFlagsFromBinding,
  getAllowUnauthorized,
  getEmbedderOptions,
  refreshOptions,
};
