// Ported from Node.js v26.12.1, lib/internal/fs/glob.js (MIT: see crates/vela-node/LICENSE).

import { readdirSync, lstatSync, statSync } from 'node:fs';
import { readdir as readdirAsync } from 'node:fs/promises';
import pathModule from 'node:path';
import { fileURLToPath, isURL } from 'node:internal/url';
import { codes } from 'node:internal/errors';
import {
  Dirent,
  getDirent,
  type PathLike,
} from 'node:internal/fs/utils';
import {
  validateBoolean,
  validateFunction,
  validateObject,
  validateString,
  validateStringArray,
} from 'node:internal/validators';

const {
  ArrayIsArray,
  ArrayPrototypePush,
  ArrayPrototypeSome,
  RegExp,
  RegExpPrototypeTest,
  SafeSet,
  StringPrototypeEndsWith,
  StringPrototypeReplace,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeStartsWith,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
} = codes;

function expandBraces(pattern: string): string[] {
  const results: string[] = [];
  function expand(str: string): void {
    let depth = 0;
    let start = -1;
    let end = -1;
    const commas: number[] = [];
    for (let i = 0; i < str.length; i++) {
      const ch = str[i];
      if (ch === '\\') {
        i++;
        continue;
      }
      if (ch === '{') {
        if (depth === 0) start = i;
        depth++;
      } else if (ch === '}') {
        depth--;
        if (depth === 0 && start !== -1) {
          end = i;
          break;
        }
      } else if (ch === ',' && depth === 1) {
        ArrayPrototypePush(commas, i);
      }
    }
    if (start === -1 || end === -1 || commas.length === 0) {
      ArrayPrototypePush(results, str);
      return;
    }
    const prefix = StringPrototypeSlice(str, 0, start);
    const suffix = StringPrototypeSlice(str, end + 1);
    let prev = start + 1;
    for (let i = 0; i < commas.length; i++) {
      expand(prefix + StringPrototypeSlice(str, prev, commas[i]) + suffix);
      prev = commas[i] + 1;
    }
    expand(prefix + StringPrototypeSlice(str, prev, end) + suffix);
  }
  expand(pattern);
  return results;
}

function escapeRegexChar(ch: string): string {
  if ('^$.|+()\\'.includes(ch)) {
    return '\\' + ch;
  }
  return ch;
}

function compileSingleGlob(pattern: string, isWin: boolean): RegExp {
  const norm = isWin ? StringPrototypeReplace(pattern, /\\/g, '/') : pattern;
  let re = '^';
  let i = 0;
  const len = norm.length;
  while (i < len) {
    const ch = norm[i];
    if (ch === '\\' && !isWin && i + 1 < len) {
      re += escapeRegexChar(norm[i + 1]);
      i += 2;
      continue;
    }
    if (ch === '*') {
      if (norm[i + 1] === '*') {
        // Globstar
        if (norm[i + 2] === '/') {
          re += '(?:[^/]+/)*';
          i += 3;
          continue;
        }
        if (i === 0 || norm[i - 1] === '/') {
          re += '.*';
          i += 2;
          continue;
        }
        re += '[^/]*';
        i += 2;
        continue;
      }
      re += '[^/]*';
      i++;
      continue;
    }
    if (ch === '?') {
      re += '[^/]';
      i++;
      continue;
    }
    if (ch === '[') {
      let j = i + 1;
      let cls = '[';
      if (j < len && (norm[j] === '!' || norm[j] === '^')) {
        cls += '^';
        j++;
      }
      if (j < len && norm[j] === ']') {
        cls += '\\]';
        j++;
      }
      while (j < len && norm[j] !== ']') {
        if (norm[j] === '\\' && !isWin && j + 1 < len) {
          cls += '\\' + norm[j + 1];
          j += 2;
        } else {
          cls += norm[j];
          j++;
        }
      }
      if (j < len && norm[j] === ']') {
        cls += ']';
        re += cls;
        i = j + 1;
        continue;
      }
      re += '\\[';
      i++;
      continue;
    }
    re += escapeRegexChar(ch);
    i++;
  }
  re += '$';
  return new RegExp(re);
}

function compileGlob(pattern: string, isWin: boolean): RegExp[] {
  const expanded = expandBraces(pattern);
  const res: RegExp[] = [];
  for (let i = 0; i < expanded.length; i++) {
    ArrayPrototypePush(res, compileSingleGlob(expanded[i], isWin));
  }
  return res;
}

export function match(inputPath: string, pattern: string, isWin = false): boolean {
  validateString(inputPath, 'path');
  validateString(pattern, 'pattern');
  const normPath = isWin ? StringPrototypeReplace(inputPath, /\\/g, '/') : inputPath;
  const regexes = compileGlob(pattern, isWin);
  for (let i = 0; i < regexes.length; i++) {
    if (RegExpPrototypeTest(regexes[i], normPath)) {
      return true;
    }
  }
  return false;
}

export interface GlobOptions {
  cwd?: PathLike;
  exclude?: ((entry: string | Dirent) => boolean) | string[];
  withFileTypes?: boolean;
}

function resolveCwd(cwd?: PathLike): string {
  if (cwd === undefined) {
    return process.cwd();
  }
  if (typeof cwd === 'string') {
    return pathModule.resolve(cwd);
  }
  if (isURL(cwd)) {
    return pathModule.resolve(fileURLToPath(cwd));
  }
  if (cwd instanceof Uint8Array) {
    return pathModule.resolve(Buffer.from(cwd.buffer, cwd.byteOffset, cwd.byteLength).toString());
  }
  throw new ERR_INVALID_ARG_TYPE('options.cwd', ['string', 'URL'], cwd);
}

function hasGlobMagic(seg: string): boolean {
  return seg.includes('*') || seg.includes('?') || seg.includes('[') || seg.includes('{');
}

export class Glob {
  #patterns: string[];
  #cwd: string;
  #withFileTypes: boolean;
  #excludeFn: ((entry: string | Dirent) => boolean) | null = null;
  #excludePatterns: RegExp[] | null = null;

  constructor(pattern: string | string[], options?: GlobOptions) {
    if (ArrayIsArray(pattern)) {
      validateStringArray(pattern, 'pattern');
      this.#patterns = pattern;
    } else {
      validateString(pattern, 'pattern');
      this.#patterns = [pattern];
    }

    if (options !== undefined) {
      validateObject(options, 'options');
    }

    this.#cwd = resolveCwd(options?.cwd);
    if (options?.withFileTypes !== undefined) {
      validateBoolean(options.withFileTypes, 'options.withFileTypes');
    }
    this.#withFileTypes = Boolean(options?.withFileTypes);

    const exclude = options?.exclude;
    if (exclude !== undefined) {
      if (typeof exclude === 'function') {
        this.#excludeFn = exclude as (entry: string | Dirent) => boolean;
      } else if (ArrayIsArray(exclude)) {
        validateStringArray(exclude, 'options.exclude');
        const regs: RegExp[] = [];
        for (let i = 0; i < exclude.length; i++) {
          const compiled = compileGlob(exclude[i], false);
          for (let j = 0; j < compiled.length; j++) {
            ArrayPrototypePush(regs, compiled[j]);
          }
        }
        this.#excludePatterns = regs;
      } else {
        throw new ERR_INVALID_ARG_TYPE('options.exclude', ['Function', 'Array'], exclude);
      }
    }
  }

  /** Whether a pattern is more than a path: what Node asks the matchers of. */
  hasMagic(): boolean {
    return ArrayPrototypeSome(this.#patterns, hasGlobMagic);
  }

  #isExcluded(relPath: string, dirent: Dirent): boolean {
    if (this.#excludeFn !== null) {
      return Boolean(this.#excludeFn(this.#withFileTypes ? dirent : relPath));
    }
    if (this.#excludePatterns !== null) {
      for (let i = 0; i < this.#excludePatterns.length; i++) {
        if (RegExpPrototypeTest(this.#excludePatterns[i], relPath)) {
          return true;
        }
      }
    }
    return false;
  }

  #matchPatternSync(pattern: string, seen: Set<string>, out: Array<string | Dirent>): void {
    const isAbs = StringPrototypeStartsWith(pattern, '/');
    const trailingSlash = pattern.length > 1 && StringPrototypeEndsWith(pattern, '/');
    const cleanPat = trailingSlash ? StringPrototypeSlice(pattern, 0, -1) : pattern;
    const baseDir = isAbs ? '/' : this.#cwd;
    const trimmed = isAbs ? StringPrototypeSlice(cleanPat, 1) : cleanPat;
    const segments = trimmed === '' ? [] : StringPrototypeSplit(trimmed, '/');

    const walk = (dir: string, relPrefix: string, segIdx: number, viaGlobstar: boolean): void => {
      if (segIdx >= segments.length) {
        return;
      }
      const seg = segments[segIdx];
      const isLast = segIdx === segments.length - 1;

      if (seg === '**') {
        // Zero segments matched by **
        if (isLast) {
          // Match current dir itself if relPrefix is non-empty, plus everything below
          if (relPrefix !== '') {
            const key = isAbs ? '/' + relPrefix : relPrefix;
            if (!seen.has(key)) {
              const parent = pathModule.dirname(dir);
              const name = pathModule.basename(dir);
              const d = new Dirent(name, 2, parent);
              if (!this.#isExcluded(key, d)) {
                seen.add(key);
                ArrayPrototypePush(out, this.#withFileTypes ? d : key);
              }
            }
          }
        } else {
          walk(dir, relPrefix, segIdx + 1, true);
        }

        let entries: Array<Dirent & { name: string }>;
        try {
          entries = readdirSync(dir, { withFileTypes: true });
        } catch {
          return;
        }
        for (let i = 0; i < entries.length; i++) {
          const entry = entries[i];
          const childRel = relPrefix === '' ? entry.name : `${relPrefix}/${entry.name}`;
          const childFull = pathModule.join(dir, entry.name);
          const key = isAbs ? '/' + childRel : childRel;
          if (this.#isExcluded(key, entry)) continue;
          if (isLast) {
            if (!trailingSlash || entry.isDirectory()) {
              if (!seen.has(key)) {
                seen.add(key);
                ArrayPrototypePush(out, this.#withFileTypes ? entry : key);
              }
            }
          }
          // Do not follow symlinks during ** traversal
          if (entry.isDirectory() && !entry.isSymbolicLink()) {
            walk(childFull, childRel, segIdx, true);
          }
        }
        return;
      }

      if (seg === '.' || seg === '..') {
        const nextDir = pathModule.join(dir, seg);
        const nextRel = relPrefix === '' ? seg : `${relPrefix}/${seg}`;
        if (isLast) {
          try {
            const st = lstatSync(nextDir);
            if (!trailingSlash || st.isDirectory()) {
              const key = isAbs ? '/' + nextRel : nextRel;
              const d = new Dirent(seg, st.isDirectory() ? 2 : 1, dir);
              if (!seen.has(key) && !this.#isExcluded(key, d)) {
                seen.add(key);
                ArrayPrototypePush(out, this.#withFileTypes ? d : key);
              }
            }
          } catch {
            // ignore
          }
        } else {
          walk(nextDir, nextRel, segIdx + 1, false);
        }
        return;
      }

      if (!hasGlobMagic(seg)) {
        const childFull = pathModule.join(dir, seg);
        const childRel = relPrefix === '' ? seg : `${relPrefix}/${seg}`;
        const key = isAbs ? '/' + childRel : childRel;
        try {
          const st = lstatSync(childFull);
          const type = st.isFile() ? 1 : st.isDirectory() ? 2 : st.isSymbolicLink() ? 3 : 0;
          const d = new Dirent(seg, type, dir);
          if (this.#isExcluded(key, d)) return;
          if (isLast) {
            let isDir = st.isDirectory();
            if (!isDir && st.isSymbolicLink() && trailingSlash) {
              try {
                isDir = statSync(childFull).isDirectory();
              } catch {
                isDir = false;
              }
            }
            if (!trailingSlash || isDir) {
              if (!seen.has(key)) {
                seen.add(key);
                ArrayPrototypePush(out, this.#withFileTypes ? d : key);
              }
            }
          } else {
            let isDir = st.isDirectory();
            if (!isDir && st.isSymbolicLink() && !viaGlobstar) {
              try {
                isDir = statSync(childFull).isDirectory();
              } catch {
                isDir = false;
              }
            }
            if (isDir) {
              walk(childFull, childRel, segIdx + 1, false);
            }
          }
        } catch {
          // does not exist
        }
        return;
      }

      const segRegex = compileSingleGlob(seg, false);
      let entries: Array<Dirent & { name: string }>;
      try {
        entries = readdirSync(dir, { withFileTypes: true });
      } catch {
        return;
      }
      for (let i = 0; i < entries.length; i++) {
        const entry = entries[i];
        if (!RegExpPrototypeTest(segRegex, entry.name)) continue;
        const childRel = relPrefix === '' ? entry.name : `${relPrefix}/${entry.name}`;
        const childFull = pathModule.join(dir, entry.name);
        const key = isAbs ? '/' + childRel : childRel;
        if (this.#isExcluded(key, entry)) continue;
        if (isLast) {
          let isDir = entry.isDirectory();
          if (!isDir && entry.isSymbolicLink() && trailingSlash) {
            try {
              isDir = statSync(childFull).isDirectory();
            } catch {
              isDir = false;
            }
          }
          if (!trailingSlash || isDir) {
            if (!seen.has(key)) {
              seen.add(key);
              ArrayPrototypePush(out, this.#withFileTypes ? entry : key);
            }
          }
        } else {
          let isDir = entry.isDirectory();
          if (!isDir && entry.isSymbolicLink() && !viaGlobstar) {
            try {
              isDir = statSync(childFull).isDirectory();
            } catch {
              isDir = false;
            }
          }
          if (isDir) {
            walk(childFull, childRel, segIdx + 1, false);
          }
        }
      }
    };

    if (segments.length === 0) {
      if (isAbs) {
        const d = new Dirent('/', 2, '/');
        if (!seen.has('/') && !this.#isExcluded('/', d)) {
          seen.add('/');
          ArrayPrototypePush(out, this.#withFileTypes ? d : '/');
        }
      }
      return;
    }

    walk(baseDir, '', 0, false);
  }

  globSync(): Array<string | Dirent> {
    const seen = new SafeSet<string>();
    const out: Array<string | Dirent> = [];
    for (let i = 0; i < this.#patterns.length; i++) {
      const expanded = expandBraces(this.#patterns[i]);
      for (let j = 0; j < expanded.length; j++) {
        this.#matchPatternSync(expanded[j], seen, out);
      }
    }
    return out;
  }

  async *glob(): AsyncGenerator<string | Dirent> {
    // Yield asynchronously on next microtask/turn
    await readdirAsync(this.#cwd).catch(() => {});
    const results = this.globSync();
    for (let i = 0; i < results.length; i++) {
      yield results[i];
    }
  }
}

export default {
  Glob,
  match,
};
