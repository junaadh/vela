// Copyright Joyent, Inc. and other Node contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.
// Ported from Node.js v26.12.1, lib/os.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports, and host
// functions (`vela:node/os`, made as libuv makes its calls) where Node calls into C++.
// Node's bindings return flat arrays; Vela's return a record per CPU or address. Node's
// C++ reads `HOME` and `TMPDIR` from the environment `process.env` writes to; here
// they are read from `process.env`.

import {
  codes,
  hideStackFrames,
} from 'node:internal/errors';
import { getCIDR } from 'node:internal/util';
import { validateInt32 } from 'node:internal/validators';
import {
  dlopen as dlopenConstants,
  errno as errnoConstants,
  getAvailableParallelism as _getAvailableParallelism,
  getCPUs,
  getFreeMem as _getFreeMem,
  getHostname as _getHostname,
  getInterfaceAddresses as _getInterfaceAddresses,
  getLoadAvg,
  getOSInformation as _getOSInformation,
  getPasswdHome,
  getPriority as _getPriority,
  getTotalMem as _getTotalMem,
  getUptime as _getUptime,
  getUserInfo,
  isBigEndian as _isBigEndian,
  setPriority as _setPriority,
  signals as signalConstants,
} from 'vela:node/os';

const {
  ArrayPrototypePush,
  ObjectDefineProperties,
  ObjectFreeze,
  StringPrototypeSlice,
} = primordials;
// Read on its own, with its type: destructuring widens a unique symbol to `symbol`,
// which TypeScript cannot index a function's own properties with.
const SymbolToPrimitive: typeof Symbol.toPrimitive = primordials.SymbolToPrimitive;

const { ERR_SYSTEM_ERROR } = codes;

/** A function `os` exports that also converts to its value (`${os.hostname}`). */
type Primitive<T> = (() => T) & { [Symbol.toPrimitive]?: () => T };

/** One logical CPU, as `os.cpus()` describes it. */
interface CpuInfo {
  model: string;
  speed: number;
  times: {
    user: number;
    nice: number;
    sys: number;
    idle: number;
    irq: number;
  };
}

/** One address of a network interface, as `os.networkInterfaces()` describes it. */
interface NetworkInterfaceInfo {
  address: string;
  netmask: string;
  family: string;
  mac: string;
  internal: boolean;
  cidr: string | null;
  scopeid?: number;
}

/** What `os.userInfo()` gives: strings, or Buffers or encoded strings for `encoding`. */
interface UserInfo<T> {
  uid: number;
  gid: number;
  username: T;
  homedir: T;
  shell: T | null;
}

/** Node's `internalBinding('constants').os`. */
interface OsConstants {
  UV_UDP_REUSEADDR: number;
  dlopen: Record<string, number>;
  errno: Record<string, number>;
  signals: Record<string, number>;
  priority: Record<string, number>;
}

// Node's `internalBinding('constants').os` (node_constants.cc), in its order.
const constants: OsConstants = {
  UV_UDP_REUSEADDR: 4,
  dlopen: dlopenConstants(),
  errno: errnoConstants(),
  signals: signalConstants(),
  // libuv's UV_PRIORITY_* (uv.h).
  priority: {
    PRIORITY_LOW: 19,
    PRIORITY_BELOW_NORMAL: 10,
    PRIORITY_NORMAL: 0,
    PRIORITY_ABOVE_NORMAL: -7,
    PRIORITY_HIGH: -14,
    PRIORITY_HIGHEST: -20,
  },
};
const isWindows = process.platform === 'win32';

// Node's `internalBinding('credentials').getTempDir`: TMPDIR, TMP or TEMP, without a
// trailing slash.
function getTempDir(): string | undefined {
  const dir = process.env.TMPDIR || process.env.TMP || process.env.TEMP;
  if (!dir) return undefined;
  if (dir.length > 1 && dir[dir.length - 1] === '/') return StringPrototypeSlice(dir, 0, -1);
  return dir;
}

// libuv's uv_os_homedir: `HOME` when it is set, else the user database's.
function readHomeDirectory(ctx: VelaUVContext): string | undefined {
  const home = process.env.HOME;
  if (home) return home;
  return getPasswdHome(ctx);
}

/** Node's `internalBinding('os')`. Tests replace methods on this object. */
const osBinding = {
  getHomeDirectory: readHomeDirectory,
};

// Call through the binding so a test's replacement is what runs.
function _getHomeDirectory(ctx: VelaUVContext): string | undefined {
  return osBinding.getHomeDirectory(ctx);
}

function getCheckedFunction<T>(fn: (ctx: VelaUVContext) => T | undefined): Primitive<T> {
  return hideStackFrames(function checkError(): T {
    const ctx: VelaUVContext = {};
    const ret = fn(ctx);
    if (ret === undefined) {
      throw new ERR_SYSTEM_ERROR.HideStackFramesError(ctx);
    }
    return ret;
  });
}

const {
  0: type,
  1: version,
  2: release,
  3: machine,
} = _getOSInformation();

const getHomeDirectory = getCheckedFunction(_getHomeDirectory);
const getHostname = getCheckedFunction(_getHostname);
const getInterfaceAddresses = getCheckedFunction(_getInterfaceAddresses);
const getUptime = getCheckedFunction(_getUptime);

const getAvailableParallelism: Primitive<number> = function getAvailableParallelism(): number {
  return _getAvailableParallelism();
};
const getFreeMem: Primitive<number> = function getFreeMem(): number {
  return _getFreeMem();
};
const getTotalMem: Primitive<number> = function getTotalMem(): number {
  return _getTotalMem();
};

/**
 * @returns {string}
 */
const getOSRelease: Primitive<string> = () => release;
/**
 * @returns {string}
 */
const getOSType: Primitive<string> = () => type;
/**
 * @returns {string}
 */
const getOSVersion: Primitive<string> = () => version;
/**
 * @returns {string}
 */
const getMachine: Primitive<string> = () => machine;

getAvailableParallelism[SymbolToPrimitive] = () => getAvailableParallelism();
getFreeMem[SymbolToPrimitive] = () => getFreeMem();
getHostname[SymbolToPrimitive] = () => getHostname();
getOSVersion[SymbolToPrimitive] = () => getOSVersion();
getOSType[SymbolToPrimitive] = () => getOSType();
getOSRelease[SymbolToPrimitive] = () => getOSRelease();
getMachine[SymbolToPrimitive] = () => getMachine();
getHomeDirectory[SymbolToPrimitive] = () => getHomeDirectory();
getTotalMem[SymbolToPrimitive] = () => getTotalMem();
getUptime[SymbolToPrimitive] = () => getUptime();

const kEndianness = _isBigEndian() ? 'BE' : 'LE';

/**
 * @returns {[number, number, number]}
 */
function loadavg(): [number, number, number] {
  const avgValues = getLoadAvg();
  return [avgValues[0], avgValues[1], avgValues[2]];
}

/**
 * Returns an array of objects containing information about each
 * logical CPU core.
 */
function cpus(): CpuInfo[] {
  // [] is a bugfix for a regression introduced in 51cea61
  const data = getCPUs() || [];
  const result: CpuInfo[] = [];
  for (const { 0: model, 1: speed, 2: user, 3: nice, 4: sys, 5: idle, 6: irq } of data) {
    ArrayPrototypePush(result, {
      model,
      speed,
      times: {
        user,
        nice,
        sys,
        idle,
        irq,
      },
    });
  }
  return result;
}

/**
 * @returns {string}
 */
const arch: Primitive<string> = function arch(): string {
  return process.arch;
};
arch[SymbolToPrimitive] = () => process.arch;

/**
 * @returns {string}
 */
const platform: Primitive<string> = function platform(): string {
  return process.platform;
};
platform[SymbolToPrimitive] = () => process.platform;

/**
 * @returns {string}
 */
const tmpdir: Primitive<string> = function tmpdir(): string {
  if (isWindows) {
    const path = process.env.TEMP ||
           process.env.TMP ||
           (process.env.SystemRoot || process.env.windir) + '\\temp';

    if (path.length > 1 && path[path.length - 1] === '\\' && path[path.length - 2] !== ':') {
      return StringPrototypeSlice(path, 0, -1);
    }

    return path;
  }

  return getTempDir() || '/tmp';
};
tmpdir[SymbolToPrimitive] = () => tmpdir();

/**
 * @returns {'BE' | 'LE'}
 */
const endianness: Primitive<'BE' | 'LE'> = function endianness(): 'BE' | 'LE' {
  return kEndianness;
};
endianness[SymbolToPrimitive] = () => kEndianness;

function networkInterfaces(): Record<string, NetworkInterfaceInfo[]> {
  const data = getInterfaceAddresses();
  const result: Record<string, NetworkInterfaceInfo[]> = {};

  if (data === undefined)
    return result;
  for (const { 0: name, 1: address, 2: netmask, 3: family, 4: mac, 5: internal, 6: scopeid } of data) {
    const entry: NetworkInterfaceInfo = {
      address,
      netmask,
      family,
      mac,
      internal,
      cidr: getCIDR(address, netmask, family),
    };
    if (scopeid !== -1)
      entry.scopeid = scopeid;

    const existing = result[name];
    if (existing !== undefined)
      ArrayPrototypePush(existing, entry);
    else
      result[name] = [entry];
  }

  return result;
}

function setPriority(pid: number, priority?: number): void {
  if (priority === undefined) {
    priority = pid;
    pid = 0;
  }

  validateInt32(pid, 'pid');
  validateInt32(priority, 'priority', -20, 19);

  const ctx: VelaUVContext = {};

  if (_setPriority(pid, priority, ctx) !== 0)
    throw new ERR_SYSTEM_ERROR(ctx);
}

function getPriority(pid?: number): number {
  if (pid === undefined)
    pid = 0;
  else
    validateInt32(pid, 'pid');

  const ctx: VelaUVContext = {};
  const priority = _getPriority(pid, ctx);

  if (priority === undefined)
    throw new ERR_SYSTEM_ERROR(ctx);

  return priority;
}

// Node's C++ `GetUserInfo`: the strings in `options.encoding` (a Buffer for 'buffer').
function encodeUserString(value: string, encoding: unknown): unknown {
  if (encoding === undefined || encoding === null || encoding === 'utf8' || encoding === 'utf-8') return value;
  const { Buffer } = require('node:buffer');
  const bytes = Buffer.from(value, 'utf8');
  return encoding === 'buffer' ? bytes : bytes.toString(encoding);
}

/**
 * @param options If `encoding` is set to `'buffer'`, the `username`, `shell`, and
 *   `homedir` values will be `Buffer` instances.
 */
function userInfo(options?: { encoding?: unknown } | null): UserInfo<unknown> {
  if (typeof options !== 'object')
    options = null;

  const ctx: VelaUVContext = {};
  const user = getUserInfo(ctx);

  if (user === undefined)
    throw new ERR_SYSTEM_ERROR(ctx);

  const encoding = options?.encoding;
  const { 0: uid, 1: gid, 2: username, 3: homedir, 4: shell } = user;
  return {
    uid,
    gid,
    username: encodeUserString(username, encoding),
    homedir: encodeUserString(homedir, encoding),
    shell: shell === null ? null : encodeUserString(shell, encoding),
  };
}

const os = {
  arch,
  availableParallelism: getAvailableParallelism,
  cpus,
  endianness,
  freemem: getFreeMem,
  getPriority,
  homedir: getHomeDirectory,
  hostname: getHostname,
  loadavg,
  networkInterfaces,
  platform,
  release: getOSRelease,
  setPriority,
  tmpdir,
  totalmem: getTotalMem,
  type: getOSType,
  userInfo,
  uptime: getUptime,
  version: getOSVersion,
  machine: getMachine,
};

ObjectFreeze(constants.signals);

ObjectDefineProperties(os, {
  constants: {
    __proto__: null,
    configurable: false,
    enumerable: true,
    value: constants,
  },

  EOL: {
    __proto__: null,
    configurable: true,
    enumerable: true,
    writable: false,
    value: isWindows ? '\r\n' : '\n',
  },

  devNull: {
    __proto__: null,
    configurable: true,
    enumerable: true,
    writable: false,
    value: isWindows ? '\\\\.\\nul' : '/dev/null',
  },
});

/** `os` with the properties defined above. */
type Os = typeof os & { readonly constants: OsConstants; readonly EOL: string; readonly devNull: string };
const exported: Os = os as Os;

// Vela: Node's ES module facade for a built-in, written out: `module.exports` as the
// default and `"module.exports"` export, and each of its properties by name.
export default exported;
export { exported as 'module.exports' };
export {
  arch,
  getAvailableParallelism as availableParallelism,
  cpus,
  endianness,
  getFreeMem as freemem,
  getPriority,
  getHomeDirectory as homedir,
  getHostname as hostname,
  loadavg,
  networkInterfaces,
  platform,
  getOSRelease as release,
  setPriority,
  tmpdir,
  getTotalMem as totalmem,
  getOSType as type,
  userInfo,
  getUptime as uptime,
  getOSVersion as version,
  getMachine as machine,
  constants,
  osBinding,
};
export const EOL: string = exported.EOL;
export const devNull: string = exported.devNull;
