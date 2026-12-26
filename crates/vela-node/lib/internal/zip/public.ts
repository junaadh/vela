// Ported from Node.js v26.12.1, lib/zlib.js and lib/internal/zip.js (MIT: see crates/vela-node/LICENSE):
// what node:zlib shows of the ZIP archive API. It is loaded when the first of these is asked for.
//
// The API is experimental. The warning comes when it is used, not when node:zlib is imported:
// each class is a thin subclass whose factories (and, for ZipBuffer, constructor) warn, each
// function is a wrapper that warns, and `instanceof` still matches what the classes beneath make.

import { emitExperimentalWarning } from 'node:internal/util';
import { ZipEntry } from 'node:internal/zip/entry';
import { ZipBuffer } from 'node:internal/zip/buffer';
import { ZipFile } from 'node:internal/zip/file';
import { createZipArchive, createZipArchiveSync, zipFiles } from 'node:internal/zip/archive';
import { getMaxZipContentSize, setMaxZipContentSize } from 'node:internal/zip/content-size';

const {
  ObjectDefineProperty,
  ReflectApply,
  SymbolHasInstance,
  ReflectGet,
} = primordials;

function emitZipExperimentalWarning(): void {
  emitExperimentalWarning('The zlib ZIP archive API');
}

function experimentalZipFunction<F extends Function>(fn: F, thisArg?: unknown): F {
  const wrapped = function(...args: unknown[]): unknown {
    emitZipExperimentalWarning();
    return ReflectApply(fn, thisArg, args);
  };
  return wrapped as Function as F;
}

class ExperimentalZipEntry extends ZipEntry {
  static [SymbolHasInstance](instance: unknown): boolean { return instance instanceof ZipEntry; }
}

class ExperimentalZipFile extends ZipFile {
  static [SymbolHasInstance](instance: unknown): boolean { return instance instanceof ZipFile; }
}

class ExperimentalZipBuffer extends ZipBuffer {
  static [SymbolHasInstance](instance: unknown): boolean { return instance instanceof ZipBuffer; }
  constructor(buffer?: ConstructorParameters<typeof ZipBuffer>[0]) {
    emitZipExperimentalWarning();
    super(buffer as ConstructorParameters<typeof ZipBuffer>[0]);
  }
}

function shadow(wrapper: Function, raw: Function, factories: string[]): void {
  for (let i = 0; i < factories.length; i++) {
    const name = factories[i];
    ObjectDefineProperty(wrapper, name, {
      __proto__: null,
      configurable: true,
      writable: true,
      value: experimentalZipFunction(ReflectGet(raw, name) as Function, raw),
    } as PropertyDescriptor);
  }
  ObjectDefineProperty(wrapper, 'name', { __proto__: null, value: raw.name } as PropertyDescriptor);
}
shadow(ExperimentalZipEntry, ZipEntry, ['read', 'create', 'createSync', 'createStream', 'createSymlink']);
shadow(ExperimentalZipFile, ZipFile, ['open', 'openSync']);
shadow(ExperimentalZipBuffer, ZipBuffer, []);

export default {
  ZipEntry: ExperimentalZipEntry,
  ZipFile: ExperimentalZipFile,
  ZipBuffer: ExperimentalZipBuffer,
  createZipArchive: experimentalZipFunction(createZipArchive),
  createZipArchiveSync: experimentalZipFunction(createZipArchiveSync),
  zipFiles: experimentalZipFunction(zipFiles),
  getMaxZipContentSize: experimentalZipFunction(getMaxZipContentSize),
  setMaxZipContentSize: experimentalZipFunction(setMaxZipContentSize),
};
