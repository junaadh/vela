// This file is a modified version of the rimraf module on npm. It has been
// modified in the following ways:
// - Use of the assert module has been replaced with core's error system.
// - All code related to the glob dependency has been removed.
// - Bring your own custom fs module is not currently supported.
// - Some basic code cleanup.
//
// Ported from Node.js v26.12.1, lib/internal/fs/rimraf.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, and ES module imports and exports in place
// of `require` and `module.exports`. (node:fs requires this module when `fs.rm` first runs,
// so node:fs has loaded by the time this module imports it.)

const {
  Promise,
  SafeSet,
} = primordials;

import { Buffer } from 'node:buffer';
import { sep } from 'node:path';
import { setTimeout } from 'node:timers';
import { isWindows } from 'node:internal/util';
import type { ErrnoException, RmOptions, ValidatedPath } from 'node:internal/fs/utils';

import {
  chmod,
  lstat,
  readdir,
  rmdir,
  stat,
  unlink,
} from 'node:fs';

const notEmptyErrorCodes = isWindows ?
  new SafeSet<string | undefined>(['ENOTEMPTY', 'EEXIST']) :
  new SafeSet<string | undefined>(['ENOTEMPTY', 'EEXIST', 'EPERM']);
const retryErrorCodes = new SafeSet<string | undefined>(
  ['EBUSY', 'EMFILE', 'ENFILE', 'ENOTEMPTY', 'EPERM']);
const epermHandler = isWindows ? fixWinEPERM : _rmdir;
const readdirEncoding = 'buffer';
const separator = Buffer.from(sep);

/** What each step calls back with: the error it ended with, if any. */
type RimrafCallback = (err: ErrnoException | null) => void;

function rimraf(path: ValidatedPath, options: RmOptions, callback: RimrafCallback): void {
  let retries = 0;

  _rimraf(path, options, function CB(err) {
    if (err) {
      if (retryErrorCodes.has(err.code) && retries < options.maxRetries) {
        retries++;
        const delay = retries * options.retryDelay;
        return setTimeout(_rimraf, delay, path, options, CB);
      }

      // The file is already gone.
      if (err.code === 'ENOENT')
        err = null;
    }

    callback(err);
  });
}


function _rimraf(path: ValidatedPath, options: RmOptions, callback: RimrafCallback): void {
  // SunOS lets the root user unlink directories. Use lstat here to make sure
  // it's not a directory.
  lstat(path, (err, stats) => {
    if (err) {
      if (err.code === 'ENOENT')
        return callback(null);

      // Windows can EPERM on stat.
      if (isWindows && err.code === 'EPERM')
        return fixWinEPERM(path, options, err, callback);
    } else if (stats?.isDirectory()) {
      return _rmdir(path, options, err, callback);
    }

    unlink(path, (err) => {
      if (err) {
        if (err.code === 'ENOENT')
          return callback(null);
        if (err.code === 'EISDIR')
          return _rmdir(path, options, err, callback);
        if (err.code === 'EPERM') {
          return epermHandler(path, options, err, callback);
        }
      }

      return callback(err);
    });
  });
}


function fixWinEPERM(path: ValidatedPath, options: RmOptions, originalErr: ErrnoException | null,
                     callback: RimrafCallback): void {
  chmod(path, 0o666, (err) => {
    if (err)
      return callback(err.code === 'ENOENT' ? null : originalErr);

    stat(path, (err, stats) => {
      if (err)
        return callback(err.code === 'ENOENT' ? null : originalErr);

      if (stats?.isDirectory())
        _rmdir(path, options, originalErr, callback);
      else
        unlink(path, callback);
    });
  });
}


function _rmdir(path: ValidatedPath, options: RmOptions, originalErr: ErrnoException | null,
                callback: RimrafCallback): void {
  rmdir(path, (err) => {
    if (err) {
      if (notEmptyErrorCodes.has(err.code))
        return _rmchildren(path, options, callback);
      if (err.code === 'ENOTDIR')
        return callback(originalErr);
    }

    callback(err);
  });
}


function _rmchildren(path: ValidatedPath, options: RmOptions, callback: RimrafCallback): void {
  const pathBuf = Buffer.from(path);

  // Vela: the 'buffer' encoding gives the names as Buffers.
  readdir(pathBuf, readdirEncoding, (err: ErrnoException | null, files?: Buffer[]) => {
    if (err || files === undefined)
      return callback(err);

    let numFiles = files.length;

    if (numFiles === 0)
      return rmdir(path, callback);

    let done = false;

    const childPathPrefix = Buffer.concat([pathBuf, separator]);

    for (let i = 0; i < files.length; i++) {
      const childPath = Buffer.concat([childPathPrefix, files[i]]);

      rimraf(childPath, options, (err) => {
        if (done)
          return;

        if (err) {
          done = true;
          return callback(err);
        }

        numFiles--;
        if (numFiles === 0)
          rmdir(path, callback);
      });
    }
  });
}


function rimrafPromises(path: ValidatedPath, options: RmOptions): Promise<void> {
  return new Promise((resolve, reject) => {
    rimraf(path, options, (err) => {
      if (err)
        return reject(err);

      resolve();
    });
  });
}

const exported = { rimraf, rimrafPromises };
export default exported;
export { exported as 'module.exports', rimraf, rimrafPromises };
