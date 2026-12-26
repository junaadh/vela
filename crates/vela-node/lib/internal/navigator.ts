// Ported from Node.js v26.12.1, lib/internal/navigator.js (MIT: see crates/vela-node/LICENSE).
// Host `arch`, `platform` and the Node version are captured at load. Reading
// `process.arch` / `process.platform` / `process.version` here would run a test's
// replacement getters the first time `navigator` is touched.

const { ObjectDefineProperties, ObjectFreeze, Symbol } = primordials;

import { getAvailableParallelism } from 'vela:node/os';
import { arch as hostArch, platform as hostPlatform } from 'vela:node/process';
import { codes } from 'node:internal/errors';
import { kEnumerableProperty } from 'node:internal/util';

const { ERR_ILLEGAL_CONSTRUCTOR } = codes;

const kInitialize: unique symbol = Symbol('kInitialize') as typeof kInitialize;

const arch = hostArch();
const platform = hostPlatform();
const nodeVersion = 'v26.12.1';

function getNavigatorPlatform(archName: string, platformName: string): string {
  if (platformName === 'darwin') {
    return 'MacIntel';
  }
  if (platformName === 'win32') {
    return 'Win32';
  }
  if (platformName === 'linux') {
    if (archName === 'ia32') return 'Linux i686';
    if (archName === 'x64') return 'Linux x86_64';
    return `Linux ${archName}`;
  }
  if (platformName === 'freebsd') {
    if (archName === 'ia32') return 'FreeBSD i386';
    if (archName === 'x64') return 'FreeBSD amd64';
    return `FreeBSD ${archName}`;
  }
  if (platformName === 'openbsd') {
    if (archName === 'ia32') return 'OpenBSD i386';
    if (archName === 'x64') return 'OpenBSD amd64';
    return `OpenBSD ${archName}`;
  }
  if (platformName === 'sunos') {
    if (archName === 'ia32') return 'SunOS i86pc';
    return `SunOS ${archName}`;
  }
  if (platformName === 'aix') {
    return 'AIX';
  }
  return `${platformName[0].toUpperCase()}${platformName.slice(1)} ${archName}`;
}

class Navigator {
  #availableParallelism: number | undefined;
  #userAgent: string | undefined;
  #platform: string | undefined;
  #languages: readonly string[] | undefined;

  constructor(token?: symbol) {
    if (token === kInitialize) {
      return;
    }
    throw new ERR_ILLEGAL_CONSTRUCTOR();
  }

  get hardwareConcurrency(): number {
    this.#availableParallelism ??= getAvailableParallelism();
    return this.#availableParallelism;
  }

  get language(): string {
    this.#languages;
    return 'en-US';
  }

  get languages(): readonly string[] {
    this.#languages ??= ObjectFreeze([this.language]);
    return this.#languages;
  }

  get userAgent(): string {
    const major = nodeVersion.slice(1, nodeVersion.indexOf('.'));
    this.#userAgent ??= `Node.js/${major}`;
    return this.#userAgent;
  }

  get platform(): string {
    this.#platform ??= getNavigatorPlatform(arch, platform);
    return this.#platform;
  }
}

ObjectDefineProperties(Navigator.prototype, {
  hardwareConcurrency: kEnumerableProperty,
  language: kEnumerableProperty,
  languages: kEnumerableProperty,
  userAgent: kEnumerableProperty,
  platform: kEnumerableProperty,
});

const navigator = new Navigator(kInitialize);

const navigatorExports = { getNavigatorPlatform, kInitialize, navigator, Navigator };
export { getNavigatorPlatform, kInitialize, navigator, Navigator };
export default navigatorExports;
export { navigatorExports as 'module.exports' };
