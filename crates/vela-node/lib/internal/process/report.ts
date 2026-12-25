// Ported from Node.js v26.12.1, lib/internal/process/report.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types and ES module imports and exports.

import { codes } from 'node:internal/errors';
import { getValidatedPath } from 'node:internal/fs/utils';
import { sep } from 'node:path';
import permission from 'node:internal/process/permission';
import {
  validateBoolean,
  validateObject,
  validateSignalName,
  validateString,
} from 'node:internal/validators';
import * as nr from 'vela:node/report_binding';

const {
  JSONParse,
} = primordials;

const {
  ERR_ACCESS_DENIED,
  ERR_SYNTHETIC,
} = codes;

const report = {
  writeReport(file?: unknown, err?: unknown): string {
    if (typeof file === 'object' && file !== null) {
      err = file;
      file = undefined;
    } else if (file !== undefined) {
      validateString(file, 'file');
      file = getValidatedPath(file);
    }
    const path = file as string | undefined;

    if (permission.isEnabled()) {
      let resource = path;
      if (resource !== undefined) {
        const directory = nr.getDirectory();
        if (directory !== '')
          resource = `${directory}${sep}${resource}`;
      } else {
        resource = process.cwd();
      }
      if (!permission.has('fs.write', resource)) {
        throw new ERR_ACCESS_DENIED(
          'Access to this API has been restricted',
          'FileSystemWrite',
          resource,
        );
      }
    }

    if (err === undefined) {
      err = new ERR_SYNTHETIC();
    } else {
      validateObject(err, 'err');
    }

    return nr.writeReport('JavaScript API', 'API', path, err);
  },
  getReport(err?: unknown): unknown {
    if (err === undefined)
      err = new ERR_SYNTHETIC();
    else
      validateObject(err, 'err');

    return JSONParse(nr.getReport(err));
  },
  get directory(): string {
    return nr.getDirectory();
  },
  set directory(dir: string) {
    validateString(dir, 'directory');
    nr.setDirectory(dir);
  },
  get filename(): string {
    return nr.getFilename();
  },
  set filename(name: string) {
    validateString(name, 'filename');
    nr.setFilename(name);
  },
  get compact(): boolean {
    return nr.getCompact();
  },
  set compact(b: boolean) {
    validateBoolean(b, 'compact');
    nr.setCompact(b);
  },
  get excludeNetwork(): boolean {
    return nr.getExcludeNetwork();
  },
  set excludeNetwork(b: boolean) {
    validateBoolean(b, 'excludeNetwork');
    nr.setExcludeNetwork(b);
  },
  get signal(): string {
    return nr.getSignal();
  },
  set signal(sig: string) {
    validateSignalName(sig, 'signal');
    removeSignalHandler();
    addSignalHandler(sig);
    nr.setSignal(sig);
  },
  get reportOnFatalError(): boolean {
    return nr.shouldReportOnFatalError();
  },
  set reportOnFatalError(trigger: boolean) {
    validateBoolean(trigger, 'trigger');

    nr.setReportOnFatalError(trigger);
  },
  get reportOnSignal(): boolean {
    return nr.shouldReportOnSignal();
  },
  set reportOnSignal(trigger: boolean) {
    validateBoolean(trigger, 'trigger');

    nr.setReportOnSignal(trigger);
    removeSignalHandler();
    addSignalHandler();
  },
  get reportOnUncaughtException(): boolean {
    return nr.shouldReportOnUncaughtException();
  },
  set reportOnUncaughtException(trigger: boolean) {
    validateBoolean(trigger, 'trigger');

    nr.setReportOnUncaughtException(trigger);
  },
  get excludeEnv(): boolean {
    return nr.getExcludeEnv();
  },
  set excludeEnv(b: boolean) {
    validateBoolean(b, 'excludeEnv');
    nr.setExcludeEnv(b);
  },
};

function addSignalHandler(sig?: string): void {
  if (nr.shouldReportOnSignal()) {
    if (typeof sig !== 'string')
      sig = nr.getSignal();

    process.on(sig, signalHandler);
  }
}

function removeSignalHandler(): void {
  const sig = nr.getSignal();

  if (sig)
    process.removeListener(sig, signalHandler);
}

function signalHandler(sig: string): void {
  nr.writeReport(sig, 'Signal', null, '');
}

export {
  addSignalHandler,
  report,
};
export { giveSubreport, reportUncaught } from 'vela:node/report_binding';
