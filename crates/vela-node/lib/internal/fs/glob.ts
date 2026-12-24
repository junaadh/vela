// Ported from Node.js v26.12.1, lib/internal/fs/glob.js (MIT: see crates/vela-node/LICENSE).

import { lstatSync, readdirSync, realpathSync, statSync } from 'node:fs';
import { lstat, readdir, realpath, stat } from 'node:fs/promises';
import { join, resolve, relative, basename, isAbsolute, dirname, parse, sep } from 'node:path';
import assert from 'node:internal/assert';
import type { Matcher, Minimatch, MinimatchOptions } from 'node:internal/deps/minimatch/index';
import { codes, hideStackFrames } from 'node:internal/errors';
import { DirentFromStats, type Dirent, type StatsInstance as Stats } from 'node:internal/fs/utils';
import { toPathIfFileURL } from 'node:internal/url';
import { kEmptyObject, isWindows, isMacOS } from 'node:internal/util';
import {
  validateBoolean,
  validateInteger,
  validateObject,
  validateString,
  validateStringArray,
} from 'node:internal/validators';

const {
  ArrayFrom,
  ArrayIsArray,
  ArrayPrototypeAt,
  ArrayPrototypeFlatMap,
  ArrayPrototypeJoin,
  ArrayPrototypeMap,
  ArrayPrototypePop,
  ArrayPrototypePush,
  ArrayPrototypeSome,
  Promise,
  PromisePrototypeThen,
  SafeMap,
  SafeSet,
  StringPrototypeEndsWith,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeStartsWith,
  StringPrototypeToLowerCase,
} = primordials;

const {
  ERR_INVALID_ARG_TYPE,
} = codes;

const realpathSyncNative = realpathSync.native;

/** A folder's entry: a Dirent of `readdir`, or one made from a stat. */
type Entry = Dirent & { name: string };

type Cached<T> = T | Promise<T>;

interface GlobOptions {
  exclude?: unknown;
  cwd?: unknown;
  followSymlinks?: boolean;
  maxDepth?: number;
  withFileTypes?: boolean;
}

let minimatch: typeof import('node:internal/deps/minimatch/index') | undefined;
function lazyMinimatch(): typeof import('node:internal/deps/minimatch/index') {
  minimatch ??= require('node:internal/deps/minimatch/index') as typeof import('node:internal/deps/minimatch/index');
  return minimatch;
}

async function getDirent(path: string): Promise<Entry | null> {
  let stat: Stats;
  try {
    stat = await lstat(path) as Stats;
  } catch {
    return null;
  }
  return new DirentFromStats(basename(path), stat, dirname(path)) as Entry;
}

function getDirentSync(path: string): Entry | null {
  let stat: Stats;
  try {
    stat = lstatSync(path) as Stats;
  } catch {
    return null;
  }
  return new DirentFromStats(basename(path), stat, dirname(path)) as Entry;
}

const validateStringArrayOrFunction = hideStackFrames((value: unknown, name: string) => {
  if (ArrayIsArray(value)) {
    for (let i = 0; i < value.length; ++i) {
      if (typeof value[i] !== 'string') {
        throw new ERR_INVALID_ARG_TYPE(`${name}[${i}]`, 'string', value[i]);
      }
    }
    return;
  }
  if (typeof value !== 'function') {
    throw new ERR_INVALID_ARG_TYPE(name, ['string[]', 'function'], value);
  }
});

function createMatcher(pattern: string, options: MinimatchOptions = kEmptyObject as MinimatchOptions): Minimatch {
  const opts = {
    __proto__: null,
    nocase: isWindows || isMacOS,
    windowsPathsNoEscape: true,
    nonegate: true,
    nocomment: true,
    optimizationLevel: 2,
    platform: process.platform,
    nocaseMagicOnly: true,
    ...options,
  };
  return new (lazyMinimatch().Minimatch)(pattern, opts);
}

function cloneSet<T>(values: Set<T>): Set<T> {
  const cloned = new SafeSet<T>();
  for (const value of values) {
    cloned.add(value);
  }
  return cloned;
}

function isOutsidePath(path: string): boolean {
  return isAbsolute(path) ||
    path === '..' ||
    StringPrototypeStartsWith(path, `..${sep}`);
}

function isStrictDescendant(path: string): boolean {
  return path !== '' && !isOutsidePath(path);
}

function pathDepth(path: string): number {
  if (path === '') {
    return 0;
  }
  if (isAbsolute(path)) {
    return Infinity;
  }
  return StringPrototypeSplit(path, sep).length;
}

function ancestorAtDepth(path: string, relativePath: string): string {
  let ancestor = path;
  if (relativePath !== '') {
    const depth = pathDepth(relativePath);
    for (let i = 0; i < depth; i++) {
      ancestor = dirname(ancestor);
    }
  }
  return ancestor;
}

function caseSensitiveRelative(path: string, otherPath: string): string {
  const pathRoot = parse(path).root;
  const otherPathRoot = parse(otherPath).root;
  if (StringPrototypeToLowerCase(pathRoot) !==
      StringPrototypeToLowerCase(otherPathRoot)) {
    return otherPath;
  }
  const pathTail = StringPrototypeSlice(path, pathRoot.length);
  const otherPathTail = StringPrototypeSlice(otherPath, otherPathRoot.length);
  const pathParts = pathTail === '' ? [] : StringPrototypeSplit(pathTail, sep);
  const otherPathParts = otherPathTail === '' ?
    [] : StringPrototypeSplit(otherPathTail, sep);
  let common = 0;
  while (common < pathParts.length &&
         common < otherPathParts.length &&
         pathParts[common] === otherPathParts[common]) {
    common++;
  }
  const parts: string[] = [];
  for (let i = common; i < pathParts.length; i++) {
    ArrayPrototypePush(parts, '..');
  }
  for (let i = common; i < otherPathParts.length; i++) {
    ArrayPrototypePush(parts, otherPathParts[i]);
  }
  return ArrayPrototypeJoin(parts, sep);
}

class Cache {
  #cache = new SafeMap<string, Set<string>>();
  // What the sync walk puts in these is a value; what the async one, a promise of it.
  #statsCache = new SafeMap<string, Cached<Entry | null>>();
  #followStatsCache = new SafeMap<string, Cached<Stats | null>>();
  #identityCache = new SafeMap<string, Cached<string | null>>();
  #identityRealpathCache = new SafeMap<string, Cached<string | null>>();
  #readdirCache = new SafeMap<string, Cached<Entry[]>>();
  #realpathCache = new SafeMap<string, Cached<string | null>>();

  stat(path: string): Cached<Entry | null> {
    const cached = this.#statsCache.get(path);
    if (cached) {
      return cached;
    }
    const promise = getDirent(path);
    this.#statsCache.set(path, promise);
    return promise;
  }
  statSync(path: string): Entry | null {
    const cached = this.#statsCache.get(path);
    // Do not return a promise from a sync function.
    if (cached && !(cached instanceof Promise)) {
      return cached;
    }
    const val = getDirentSync(path);
    this.#statsCache.set(path, val);
    return val;
  }
  followStat(path: string): Cached<Stats | null> {
    const cached = this.#followStatsCache.get(path);
    if (cached) {
      return cached;
    }
    const promise = PromisePrototypeThen(stat(path) as Promise<Stats>, null, () => null);
    this.#followStatsCache.set(path, promise);
    return promise;
  }
  followStatSync(path: string): Stats | null {
    const cached = this.#followStatsCache.get(path);
    if (cached && !(cached instanceof Promise)) {
      return cached;
    }
    let val: Stats | null;
    try {
      val = statSync(path) as Stats;
    } catch {
      val = null;
    }
    this.#followStatsCache.set(path, val);
    return val;
  }
  identity(path: string): Cached<string | null> {
    const cached = this.#identityCache.get(path);
    if (cached) {
      return cached;
    }
    const promise = PromisePrototypeThen(
      lstat(path) as Promise<Stats>,
      ({ dev, ino }: Stats) => `${dev}:${ino}`,
      () => null,
    );
    this.#identityCache.set(path, promise);
    return promise;
  }
  identitySync(path: string): string | null {
    const cached = this.#identityCache.get(path);
    if (cached && !(cached instanceof Promise)) {
      return cached;
    }
    let val: string | null;
    try {
      const { dev, ino } = lstatSync(path) as Stats;
      val = `${dev}:${ino}`;
    } catch {
      val = null;
    }
    this.#identityCache.set(path, val);
    return val;
  }
  identityRealpath(path: string): Cached<string | null> {
    const cached = this.#identityRealpathCache.get(path);
    if (cached) {
      return cached;
    }
    const promise = PromisePrototypeThen(realpath(path) as Promise<string>, null, () => null);
    this.#identityRealpathCache.set(path, promise);
    return promise;
  }
  identityRealpathSync(path: string): string | null {
    const cached = this.#identityRealpathCache.get(path);
    if (cached && !(cached instanceof Promise)) {
      return cached;
    }
    let val: string | null;
    try {
      val = realpathSyncNative(path) as string;
    } catch {
      val = null;
    }
    this.#identityRealpathCache.set(path, val);
    return val;
  }
  realpath(path: string): Cached<string | null> {
    const cached = this.#realpathCache.get(path);
    if (cached) {
      return cached;
    }
    const promise = PromisePrototypeThen(realpath(path) as Promise<string>, null, () => null);
    this.#realpathCache.set(path, promise);
    return promise;
  }
  realpathSync(path: string): string | null {
    const cached = this.#realpathCache.get(path);
    if (cached && !(cached instanceof Promise)) {
      return cached;
    }
    let val: string | null;
    try {
      val = realpathSync(path) as string;
    } catch {
      val = null;
    }
    this.#realpathCache.set(path, val);
    return val;
  }
  addToStatCache(path: string, val: Entry) {
    this.#statsCache.set(path, val);
  }
  async readdir(path: string): Promise<Entry[]> {
    const cached = this.#readdirCache.get(path);
    if (cached) {
      return cached;
    }
    const promise = PromisePrototypeThen(readdir(path, { withFileTypes: true }) as Promise<Entry[]>, null, (): Entry[] => []);
    this.#readdirCache.set(path, promise);
    return promise;
  }
  readdirSync(path: string): Entry[] {
    const cached = this.#readdirCache.get(path);
    if (cached) {
      return cached as Entry[];
    }
    let val: Entry[];
    try {
      val = readdirSync(path, { withFileTypes: true }) as Entry[];
    } catch {
      val = [];
    }
    this.#readdirCache.set(path, val);
    return val;
  }
  add(path: string, pattern: Pattern) {
    let cache = this.#cache.get(path);
    if (!cache) {
      cache = new SafeSet();
      this.#cache.set(path, cache);
    }
    const originalSize = cache.size;
    pattern.indexes.forEach((index) => cache.add(pattern.cacheKey(index)));
    return cache.size !== originalSize + pattern.indexes.size;
  }
  seen(path: string, pattern: Pattern, index: number) {
    return this.#cache.get(path)?.has(pattern.cacheKey(index));
  }
}

class DepthLimiter {
  #root: string;
  #maxDepth: number;
  #cache: Cache;
  #relativeCache = new SafeMap<string, Cached<string>>();

  constructor(root: string, maxDepth: number, cache: Cache) {
    this.#root = resolve(root);
    this.#maxDepth = maxDepth;
    this.#cache = cache;
  }

  #relativeCandidate(path: string): { __proto__?: null; pathFromRoot: string; caseVariantRoot?: string; differentPath?: string } {
    const fullpath = resolve(this.#root, path);
    const pathFromRoot = relative(this.#root, fullpath);
    if (isWindows && !isOutsidePath(pathFromRoot)) {
      return {
        __proto__: null,
        pathFromRoot,
        caseVariantRoot: ancestorAtDepth(fullpath, pathFromRoot),
        differentPath: caseSensitiveRelative(this.#root, fullpath),
      };
    }
    if (isMacOS && !isAbsolute(pathFromRoot) && isOutsidePath(pathFromRoot)) {
      const foldedPathFromRoot = relative(
        StringPrototypeToLowerCase(this.#root),
        StringPrototypeToLowerCase(fullpath),
      );
      if (!isOutsidePath(foldedPathFromRoot)) {
        return {
          __proto__: null,
          pathFromRoot: foldedPathFromRoot,
          caseVariantRoot: ancestorAtDepth(fullpath, foldedPathFromRoot),
          differentPath: pathFromRoot,
        };
      }
    }
    return { __proto__: null, pathFromRoot };
  }

  #isSamePath(path: string, otherPath: string): boolean {
    if (path === otherPath) {
      return true;
    }
    if (isWindows) {
      const realPath = this.#cache.identityRealpathSync(path);
      return realPath !== null &&
        realPath === this.#cache.identityRealpathSync(otherPath);
    }
    const identity = this.#cache.identitySync(path);
    return identity !== null &&
      identity === this.#cache.identitySync(otherPath);
  }

  async #isSamePathAsync(path: string, otherPath: string): Promise<boolean> {
    if (path === otherPath) {
      return true;
    }
    if (isWindows) {
      const realPath = await this.#cache.identityRealpath(path);
      return realPath !== null &&
        realPath === await this.#cache.identityRealpath(otherPath);
    }
    const identity = await this.#cache.identity(path);
    return identity !== null &&
      identity === await this.#cache.identity(otherPath);
  }

  #relativeFromRoot(path: string): string {
    const cached = this.#relativeCache.get(path);
    if (cached !== undefined && !(cached instanceof Promise)) {
      return cached;
    }
    const candidate = this.#relativeCandidate(path);
    const relativePath = candidate.caseVariantRoot === undefined ||
        this.#isSamePath(this.#root, candidate.caseVariantRoot) ?
      candidate.pathFromRoot :
      candidate.differentPath as string;
    this.#relativeCache.set(path, relativePath);
    return relativePath;
  }

  #relativeFromRootAsync(path: string): Cached<string> {
    const cached = this.#relativeCache.get(path);
    if (cached !== undefined) {
      return cached;
    }
    const candidate = this.#relativeCandidate(path);
    if (candidate.caseVariantRoot === undefined) {
      this.#relativeCache.set(path, candidate.pathFromRoot);
      return candidate.pathFromRoot;
    }
    const promise = PromisePrototypeThen(
      this.#isSamePathAsync(this.#root, candidate.caseVariantRoot),
      (isSamePath) => (isSamePath ?
        candidate.pathFromRoot :
        candidate.differentPath as string),
    );
    this.#relativeCache.set(path, promise);
    return promise;
  }

  #ancestorCandidate(path: string): { __proto__?: null; fullpath: string; needsIdentity: boolean } | null {
    const fullpath = resolve(this.#root, path);
    const rootFromPath = relative(fullpath, this.#root);
    if (isStrictDescendant(rootFromPath)) {
      return { __proto__: null, fullpath, needsIdentity: isWindows };
    }
    if (isMacOS) {
      const foldedRootFromPath = relative(
        StringPrototypeToLowerCase(fullpath),
        StringPrototypeToLowerCase(this.#root),
      );
      if (isStrictDescendant(foldedRootFromPath)) {
        return { __proto__: null, fullpath, needsIdentity: true };
      }
    }
    return null;
  }

  #isAncestorOfRoot(path: string): boolean {
    const candidate = this.#ancestorCandidate(path);
    if (candidate === null) {
      return false;
    }
    if (!candidate.needsIdentity) {
      return true;
    }
    const realRoot = this.#cache.identityRealpathSync(this.#root);
    const realFullpath = this.#cache.identityRealpathSync(candidate.fullpath);
    if (realRoot === null || realFullpath === null) {
      return false;
    }
    const realRootFromPath = isWindows ?
      caseSensitiveRelative(realFullpath, realRoot) :
      relative(realFullpath, realRoot);
    return isStrictDescendant(realRootFromPath);
  }

  async #isAncestorOfRootAsync(path: string): Promise<boolean> {
    const candidate = this.#ancestorCandidate(path);
    if (candidate === null) {
      return false;
    }
    if (!candidate.needsIdentity) {
      return true;
    }
    const realRoot = await this.#cache.identityRealpath(this.#root);
    const realFullpath =
      await this.#cache.identityRealpath(candidate.fullpath);
    if (realRoot === null || realFullpath === null) {
      return false;
    }
    const realRootFromPath = isWindows ?
      caseSensitiveRelative(realFullpath, realRoot) :
      relative(realFullpath, realRoot);
    return isStrictDescendant(realRootFromPath);
  }

  includes(path: string): boolean {
    return pathDepth(this.#relativeFromRoot(path)) <= this.#maxDepth;
  }

  async includesAsync(path: string): Promise<boolean> {
    return pathDepth(await this.#relativeFromRootAsync(path)) <= this.#maxDepth;
  }

  canTraverse(path: string, isAbsolutePattern: boolean): boolean {
    return (isAbsolutePattern && this.#isAncestorOfRoot(path)) ||
      pathDepth(this.#relativeFromRoot(path)) < this.#maxDepth;
  }

  async canTraverseAsync(path: string, isAbsolutePattern: boolean): Promise<boolean> {
    return (isAbsolutePattern && await this.#isAncestorOfRootAsync(path)) ||
      pathDepth(await this.#relativeFromRootAsync(path)) < this.#maxDepth;
  }
}

function createDepthLimiter(root: string, maxDepth: number | null | undefined, cache: Cache): DepthLimiter | null {
  if (maxDepth == null || maxDepth === Infinity) {
    return null;
  }
  validateInteger(maxDepth, 'options.maxDepth', 0);
  return new DepthLimiter(root, maxDepth, cache);
}

class Pattern {
  #pattern: Matcher[];
  #globStrings: string[];
  indexes: Set<number>;
  symlinks: Set<number>;
  realpaths: Set<string>;
  last: number;
  isAbsolute: boolean;

  constructor(pattern: Matcher[], globStrings: string[], indexes: Set<number>, symlinks: Set<number>,
              isAbsolute: boolean, realpaths: Set<string> = new SafeSet<string>()) {
    this.#pattern = pattern;
    this.#globStrings = globStrings;
    this.indexes = indexes;
    this.symlinks = symlinks;
    this.isAbsolute = isAbsolute;
    this.realpaths = realpaths;
    this.last = pattern.length - 1;
  }

  isLast(isDirectory: boolean): boolean {
    return this.indexes.has(this.last) ||
      (this.at(-1) === '' && isDirectory &&
      this.indexes.has(this.last - 1) && this.at(-2) === lazyMinimatch().GLOBSTAR);
  }
  isFirst() {
    return this.indexes.has(0);
  }
  get hasSeenSymlinks() {
    return ArrayPrototypeSome(ArrayFrom(this.indexes), (i) => !this.symlinks.has(i));
  }
  at(index: number): Matcher | undefined {
    return ArrayPrototypeAt(this.#pattern, index);
  }
  child(indexes: Set<number>, symlinks: Set<number> = new SafeSet<number>(), realpaths = this.realpaths): Pattern {
    return new Pattern(this.#pattern, this.#globStrings, indexes, symlinks, this.isAbsolute, realpaths);
  }
  test(index: number, path: string): boolean {
    if (index > this.#pattern.length) {
      return false;
    }
    const pattern = this.#pattern[index];
    if (pattern === lazyMinimatch().GLOBSTAR) {
      return true;
    }
    if (typeof pattern === 'string') {
      return pattern === path;
    }
    if (typeof pattern?.test === 'function') {
      return pattern.test(path);
    }
    return false;
  }

  cacheKey(index: number): string {
    let key = '';
    for (let i = index; i < this.#globStrings.length; i++) {
      key += this.#globStrings[i];
      if (i !== this.#globStrings.length - 1) {
        key += '/';
      }
    }
    return key;
  }
}

/** A SafeSet whose `add` answers false for what is excluded. */
const BaseSet: new () => {
  add(value: string): unknown;
  has(value: string): boolean;
  [Symbol.iterator](): IterableIterator<string>;
} = SafeSet;

class ResultSet extends BaseSet {
  #root = '.';
  #isExcluded: (path: string) => boolean = () => false;

  setup(root: string, isExcludedFn: (path: string) => boolean) {
    this.#root = root;
    this.#isExcluded = isExcludedFn;
  }

  add(value: string): boolean {
    if (this.#isExcluded(resolve(this.#root, value))) {
      return false;
    }
    super.add(value);
    return true;
  }
}

class Glob {
  #root: string;
  #exclude: ((entry: string | Entry) => unknown) | undefined;
  #cache = new Cache();
  #results = new ResultSet();
  #queue: Array<{ path: string; patterns: Pattern[] }> = [];
  #subpatterns = new SafeMap<string, Pattern[]>();
  #patterns: Pattern[];
  #withFileTypes: boolean;
  #followSymlinks = false;
  #depthLimiter: DepthLimiter | null;
  #isExcluded: (path: string) => boolean = () => false;
  matchers: Minimatch[];

  constructor(pattern: string | string[], options: GlobOptions = kEmptyObject as GlobOptions) {
    validateObject(options, 'options');
    const { exclude, cwd, followSymlinks, maxDepth, withFileTypes } = options;
    this.#root = (toPathIfFileURL(cwd) ?? '.') as string;
    if (followSymlinks != null) {
      validateBoolean(followSymlinks, 'options.followSymlinks');
      this.#followSymlinks = followSymlinks;
    }
    this.#depthLimiter =
      createDepthLimiter(this.#root, maxDepth, this.#cache);
    this.#withFileTypes = !!withFileTypes;
    if (exclude != null) {
      validateStringArrayOrFunction(exclude, 'options.exclude');
      if (ArrayIsArray(exclude)) {
        assert(typeof this.#root === 'string');
        // Convert the path part of exclude patterns to absolute paths for
        // consistent comparison before instantiating matchers.
        const matchers = (exclude as string[])
          .map((pattern) => resolve(this.#root, pattern))
          // Exclude matching is a pure string comparison with no filesystem
          // lookups, so unlike include patterns, literal patterns must also
          // match case-insensitively on case-insensitive platforms.
          .map((pattern) => createMatcher(pattern, { nocaseMagicOnly: false }));
        this.#isExcluded = (value) =>
          matchers.some((matcher) => matcher.match(value));
        this.#results.setup(this.#root, this.#isExcluded);
      } else {
        this.#exclude = exclude as (entry: string | Entry) => unknown;
      }
    }
    let patterns: string[];
    if (typeof pattern === 'object') {
      validateStringArray(pattern, 'patterns');
      patterns = pattern as string[];
    } else {
      validateString(pattern, 'patterns');
      patterns = [pattern as string];
    }
    this.matchers = ArrayPrototypeMap(patterns, (pattern: string) => createMatcher(pattern));
    this.#patterns = ArrayPrototypeFlatMap(this.matchers, (matcher: Minimatch): Pattern[] =>
      ArrayPrototypeMap(matcher.set, (pattern: Matcher[], i: number) => new Pattern(
        pattern,
        matcher.globParts[i],
        new SafeSet<number>().add(0),
        new SafeSet<number>(),
        isAbsolute(ArrayPrototypeJoin(matcher.globParts[i], sep)),
      ))) as Pattern[];
  }

  #addResult(path: string) {
    return (this.#depthLimiter === null ||
      this.#depthLimiter.includes(path)) &&
      this.#results.add(path);
  }

  async #addResultAsync(path: string) {
    return await (this.#depthLimiter as DepthLimiter).includesAsync(path) &&
      this.#results.add(path);
  }

  #canTraverse(path: string, pattern: Pattern) {
    return this.#depthLimiter === null ||
      this.#depthLimiter.canTraverse(path, pattern.isAbsolute);
  }

  async #canTraverseAsync(path: string, pattern: Pattern) {
    return (this.#depthLimiter as DepthLimiter).canTraverseAsync(path, pattern.isAbsolute);
  }

  globSync(): Array<string | Entry | null> {
    ArrayPrototypePush(this.#queue, { __proto__: null, path: '.', patterns: this.#patterns });
    while (this.#queue.length > 0) {
      const item = ArrayPrototypePop(this.#queue) as { path: string; patterns: Pattern[] };
      for (let i = 0; i < item.patterns.length; i++) {
        this.#addSubpatterns(item.path, item.patterns[i]);
      }
      this.#subpatterns
        .forEach((patterns, path) => ArrayPrototypePush(this.#queue, { __proto__: null, path, patterns }));
      this.#subpatterns.clear();
    }
    return ArrayFrom(
      this.#results,
      this.#withFileTypes ? (path: string): string | Entry | null => this.#cache.statSync(
        isAbsolute(path) ?
          path :
          join(this.#root, path),
      ) : (path: string): string | Entry | null => path,
    );
  }
  #isDirectorySync(path: string, stat: Entry | null, pattern: Pattern): boolean {
    if (stat?.isDirectory()) {
      return true;
    }
    if (!stat?.isSymbolicLink()) {
      return false;
    }
    if (this.#followSymlinks) {
      return !!this.#cache.followStatSync(path)?.isDirectory();
    }
    return pattern.hasSeenSymlinks;
  }
  async #isDirectory(path: string, stat: Entry | null, pattern: Pattern): Promise<boolean> {
    if (stat?.isDirectory()) {
      return true;
    }
    if (!stat?.isSymbolicLink()) {
      return false;
    }
    if (this.#followSymlinks) {
      return !!(await this.#cache.followStat(path))?.isDirectory();
    }
    return pattern.hasSeenSymlinks;
  }
  #nextRealpathsSync(path: string, isDirectory: boolean, pattern: Pattern) {
    if (!this.#followSymlinks || !isDirectory) {
      return pattern.realpaths;
    }
    const real = this.#cache.realpathSync(path);
    if (real === null) {
      return pattern.realpaths;
    }
    const realpaths = cloneSet(pattern.realpaths);
    realpaths.add(real);
    return realpaths;
  }
  async #nextRealpaths(path: string, isDirectory: boolean, pattern: Pattern) {
    if (!this.#followSymlinks || !isDirectory) {
      return pattern.realpaths;
    }
    const real = await this.#cache.realpath(path);
    if (real === null) {
      return pattern.realpaths;
    }
    const realpaths = cloneSet(pattern.realpaths);
    realpaths.add(real);
    return realpaths;
  }
  async #isCyclic(path: string, isDirectory: boolean, pattern: Pattern) {
    if (!this.#followSymlinks || !isDirectory) {
      return false;
    }
    const real = await this.#cache.realpath(path);
    return real !== null && pattern.realpaths.has(real);
  }
  #isCyclicSync(path: string, isDirectory: boolean, pattern: Pattern) {
    if (!this.#followSymlinks || !isDirectory) {
      return false;
    }
    const real = this.#cache.realpathSync(path);
    return real !== null && pattern.realpaths.has(real);
  }
  #addSubpattern(path: string, pattern: Pattern) {
    if (this.#isExcluded(path)) {
      return;
    }
    const fullpath = resolve(this.#root, path);

    // If path is a directory, add trailing slash and test patterns again.
    if (this.#isExcluded(`${fullpath}/`) && this.#cache.statSync(fullpath)?.isDirectory()) {
      return;
    }

    if (this.#exclude) {
      if (this.#withFileTypes) {
        const stat = this.#cache.statSync(path);
        if (stat !== null) {
          if (this.#exclude(stat)) {
            return;
          }
        }
      } else if (this.#exclude(path)) {
        return;
      }
    }
    if (!this.#subpatterns.has(path)) {
      this.#subpatterns.set(path, [pattern]);
    } else {
      ArrayPrototypePush(this.#subpatterns.get(path) as Pattern[], pattern);
    }
  }
  #addSubpatterns(path: string, pattern: Pattern) {
    const seen = this.#cache.add(path, pattern);
    if (seen) {
      return;
    }
    const fullpath = resolve(this.#root, path);
    const stat = this.#cache.statSync(fullpath);
    const last = pattern.last;
    const isDirectory = this.#isDirectorySync(fullpath, stat, pattern);
    const isLast = pattern.isLast(isDirectory);
    const isFirst = pattern.isFirst();

    if (this.#isExcluded(fullpath)) {
      return;
    }
    if (isFirst && isWindows && typeof pattern.at(0) === 'string' && StringPrototypeEndsWith(pattern.at(0) as string, ':')) {
      // Absolute path, go to root
      this.#addSubpattern(`${pattern.at(0) as string}\\`, pattern.child(new SafeSet<number>().add(1)));
      return;
    }
    if (isFirst && pattern.at(0) === '') {
      // Absolute path, go to root
      this.#addSubpattern('/', pattern.child(new SafeSet<number>().add(1)));
      return;
    }
    if (isFirst && pattern.at(0) === '..') {
      // Start with .., go to parent
      this.#addSubpattern('../', pattern.child(new SafeSet<number>().add(1)));
      return;
    }
    if (isFirst && pattern.at(0) === '.') {
      // Start with ., proceed
      this.#addSubpattern('.', pattern.child(new SafeSet<number>().add(1)));
      return;
    }

    if (isLast && typeof pattern.at(-1) === 'string') {
      // Add result if it exists
      const p = pattern.at(-1) as string;
      const stat = this.#cache.statSync(join(fullpath, p));
      if (stat && (p || isDirectory)) {
        this.#addResult(join(path, p));
      }
      if (pattern.indexes.size === 1 && pattern.indexes.has(last)) {
        return;
      }
    } else if (isLast && pattern.at(-1) === lazyMinimatch().GLOBSTAR &&
     (path !== '.' || pattern.at(0) === '.' || (last === 0 && stat))) {
      // If pattern ends with **, add to results
      // if path is ".", add it only if pattern starts with "." or pattern is exactly "**"
      this.#addResult(path);
    }

    if (!isDirectory ||
        !this.#canTraverse(path, pattern) ||
        this.#isCyclicSync(fullpath, isDirectory, pattern)) {
      return;
    }

    const nextRealpaths = this.#nextRealpathsSync(fullpath, isDirectory, pattern);

    let children: Entry[];
    const firstPattern = pattern.indexes.size === 1 && pattern.at(pattern.indexes.values().next().value as number);
    if (typeof firstPattern === 'string') {
      const stat = this.#cache.statSync(join(fullpath, firstPattern));
      if (stat) {
        stat.name = firstPattern;
        children = [stat];
      } else {
        return;
      }
    } else {
      children = this.#cache.readdirSync(fullpath);
    }

    for (let i = 0; i < children.length; i++) {
      const entry = children[i];
      const entryPath = join(path, entry.name as string);
      const entryFullpath = join(fullpath, entry.name as string);
      this.#cache.addToStatCache(entryFullpath, entry);
      const entryIsDirectory = entry.isDirectory() ||
        (this.#followSymlinks && entry.isSymbolicLink() && !!this.#cache.followStatSync(entryFullpath)?.isDirectory());

      const subPatterns = new SafeSet<number>();
      const nSymlinks = new SafeSet<number>();
      for (const index of pattern.indexes) {
        // For each child, check potential patterns
        const current = pattern.at(index);
        const nextIndex = index + 1;
        const next = pattern.at(nextIndex);
        const fromSymlink = !this.#followSymlinks && pattern.symlinks.has(index);

        if (current === lazyMinimatch().GLOBSTAR) {
          const isDot = (entry.name as string)[0] === '.';
          const nextMatches = pattern.test(nextIndex, entry.name as string);

          let nextNonGlobIndex = nextIndex;
          while (pattern.at(nextNonGlobIndex) === lazyMinimatch().GLOBSTAR) {
            nextNonGlobIndex++;
          }

          const matchesDot = isDot && pattern.test(nextNonGlobIndex, entry.name as string);

          if ((isDot && !matchesDot) ||
              (this.#exclude && this.#exclude(this.#withFileTypes ? entry : entry.name as string))) {
            continue;
          }
          if (!fromSymlink && entryIsDirectory) {
            // If directory, add ** to its potential patterns
            subPatterns.add(index);
          } else if (!fromSymlink && index === last) {
            // If ** is last, add to results
            this.#addResult(entryPath);
          }

          // Any pattern after ** is also a potential pattern
          // so we can already test it here
          if (nextMatches && nextIndex === last && !isLast) {
            // If next pattern is the last one, add to results
            this.#addResult(entryPath);
          } else if (nextMatches && entryIsDirectory) {
            // Pattern matched, meaning two patterns forward
            // are also potential patterns
            // e.g **/b/c when entry is a/b - add c to potential patterns
            subPatterns.add(index + 2);
          }
          if ((nextMatches || pattern.at(0) === '.') &&
           entryIsDirectory && !fromSymlink) {
            // If pattern after ** matches, or pattern starts with "."
            // and entry is a directory, add to potential patterns
            subPatterns.add(nextIndex);
          }

          if (!this.#followSymlinks && entry.isSymbolicLink()) {
            nSymlinks.add(index);
          }

          if (next === '..' && entryIsDirectory) {
            // In case pattern is "**/..",
            // both parent and current directory should be added to the queue
            // if this is the last pattern, add to results instead
            const parent = join(path, '..');
            if (nextIndex < last) {
              if (!this.#subpatterns.has(path) && !this.#cache.seen(path, pattern, nextIndex + 1)) {
                this.#subpatterns.set(path, [pattern.child(new SafeSet<number>().add(nextIndex + 1))]);
              }
              if (!this.#subpatterns.has(parent) && !this.#cache.seen(parent, pattern, nextIndex + 1)) {
                this.#subpatterns.set(parent, [pattern.child(new SafeSet<number>().add(nextIndex + 1))]);
              }
            } else {
              if (!this.#cache.seen(path, pattern, nextIndex)) {
                this.#cache.add(path, pattern.child(new SafeSet<number>().add(nextIndex)));
                this.#addResult(path);
              }
              if (!this.#cache.seen(path, pattern, nextIndex) || !this.#cache.seen(parent, pattern, nextIndex)) {
                this.#cache.add(parent, pattern.child(new SafeSet<number>().add(nextIndex)));
                this.#addResult(parent);
              }
            }
          }
        }
        if (typeof current === 'string') {
          if (pattern.test(index, entry.name as string) && index !== last) {
            // If current pattern matches entry name
            // the next pattern is a potential pattern
            subPatterns.add(nextIndex);
          } else if (current === '.' && pattern.test(nextIndex, entry.name as string)) {
            // If current pattern is ".", proceed to test next pattern
            if (nextIndex === last) {
              this.#addResult(entryPath);
            } else {
              subPatterns.add(nextIndex + 1);
            }
          }
        }
        if (typeof current === 'object' && pattern.test(index, entry.name as string)) {
          // If current pattern is a regex that matches entry name (e.g *.js)
          // add next pattern to potential patterns, or to results if it's the last pattern
          if (index === last) {
            this.#addResult(entryPath);
          } else if (entryIsDirectory) {
            subPatterns.add(nextIndex);
          }
        }
      }
      if (subPatterns.size > 0) {
        // If there are potential patterns, add to queue
        this.#addSubpattern(entryPath, pattern.child(subPatterns, nSymlinks, nextRealpaths));
      }
    }
  }


  async* glob(): AsyncGenerator<string | Entry | null> {
    ArrayPrototypePush(this.#queue, { __proto__: null, path: '.', patterns: this.#patterns });
    while (this.#queue.length > 0) {
      const item = ArrayPrototypePop(this.#queue) as { path: string; patterns: Pattern[] };
      for (let i = 0; i < item.patterns.length; i++) {
        yield* this.#iterateSubpatterns(item.path, item.patterns[i]);
      }
      this.#subpatterns
        .forEach((patterns, path) => ArrayPrototypePush(this.#queue, { __proto__: null, path, patterns }));
      this.#subpatterns.clear();
    }
  }
  async* #iterateSubpatterns(path: string, pattern: Pattern): AsyncGenerator<string | Entry | null> {
    const seen = this.#cache.add(path, pattern);
    if (seen) {
      return;
    }
    const fullpath = resolve(this.#root, path);
    const stat = await this.#cache.stat(fullpath);
    const last = pattern.last;
    const isDirectory = await this.#isDirectory(fullpath, stat, pattern);
    const isLast = pattern.isLast(isDirectory);
    const isFirst = pattern.isFirst();
    const finiteDepth = this.#depthLimiter !== null;

    if (this.#isExcluded(fullpath)) {
      return;
    }
    if (isFirst && isWindows && typeof pattern.at(0) === 'string' && StringPrototypeEndsWith(pattern.at(0) as string, ':')) {
      // Absolute path, go to root
      this.#addSubpattern(`${pattern.at(0) as string}\\`, pattern.child(new SafeSet<number>().add(1)));
      return;
    }
    if (isFirst && pattern.at(0) === '') {
      // Absolute path, go to root
      this.#addSubpattern('/', pattern.child(new SafeSet<number>().add(1)));
      return;
    }
    if (isFirst && pattern.at(0) === '..') {
      // Start with .., go to parent
      this.#addSubpattern('../', pattern.child(new SafeSet<number>().add(1)));
      return;
    }
    if (isFirst && pattern.at(0) === '.') {
      // Start with ., proceed
      this.#addSubpattern('.', pattern.child(new SafeSet<number>().add(1)));
      return;
    }

    if (isLast && typeof pattern.at(-1) === 'string') {
      // Add result if it exists
      const p = pattern.at(-1) as string;
      const stat = await this.#cache.stat(join(fullpath, p));
      if (stat && (p || isDirectory)) {
        const result = join(path, p);
        if (!this.#results.has(result)) {
          if (!finiteDepth ?
            this.#results.add(result) :
            await this.#addResultAsync(result)) {
            yield this.#withFileTypes ? stat : result;
          }
        }
      }
      if (pattern.indexes.size === 1 && pattern.indexes.has(last)) {
        return;
      }
    } else if (isLast && pattern.at(-1) === lazyMinimatch().GLOBSTAR &&
     (path !== '.' || pattern.at(0) === '.' || (last === 0 && stat))) {
      // If pattern ends with **, add to results
      // if path is ".", add it only if pattern starts with "." or pattern is exactly "**"
      if (!this.#results.has(path)) {
        if (!finiteDepth ?
          this.#results.add(path) :
          await this.#addResultAsync(path)) {
          yield this.#withFileTypes ? stat : path;
        }
      }
    }

    let canTraverse = true;
    if (isDirectory && finiteDepth) {
      canTraverse = await this.#canTraverseAsync(path, pattern);
    }
    if (!isDirectory ||
        !canTraverse ||
        await this.#isCyclic(fullpath, isDirectory, pattern)) {
      return;
    }

    const nextRealpaths = await this.#nextRealpaths(fullpath, isDirectory, pattern);

    let children: Entry[];
    const firstPattern = pattern.indexes.size === 1 && pattern.at(pattern.indexes.values().next().value as number);
    if (typeof firstPattern === 'string') {
      const stat = await this.#cache.stat(join(fullpath, firstPattern));
      if (stat) {
        stat.name = firstPattern;
        children = [stat];
      } else {
        return;
      }
    } else {
      children = await this.#cache.readdir(fullpath);
    }

    for (let i = 0; i < children.length; i++) {
      const entry = children[i];
      const entryPath = join(path, entry.name as string);
      const entryFullpath = join(fullpath, entry.name as string);
      this.#cache.addToStatCache(entryFullpath, entry);
      const entryIsDirectory = entry.isDirectory() ||
        (this.#followSymlinks &&
         entry.isSymbolicLink() &&
         !!(await this.#cache.followStat(entryFullpath))?.isDirectory());

      const subPatterns = new SafeSet<number>();
      const nSymlinks = new SafeSet<number>();
      for (const index of pattern.indexes) {
        // For each child, check potential patterns
        const current = pattern.at(index);
        const nextIndex = index + 1;
        const next = pattern.at(nextIndex);
        const fromSymlink = !this.#followSymlinks && pattern.symlinks.has(index);

        if (current === lazyMinimatch().GLOBSTAR) {
          const isDot = (entry.name as string)[0] === '.';
          const nextMatches = pattern.test(nextIndex, entry.name as string);

          let nextNonGlobIndex = nextIndex;
          while (pattern.at(nextNonGlobIndex) === lazyMinimatch().GLOBSTAR) {
            nextNonGlobIndex++;
          }

          const matchesDot = isDot && pattern.test(nextNonGlobIndex, entry.name as string);

          if ((isDot && !matchesDot) ||
              (this.#exclude && this.#exclude(this.#withFileTypes ? entry : entry.name as string))) {
            continue;
          }
          if (!fromSymlink && entryIsDirectory) {
            // If directory, add ** to its potential patterns
            subPatterns.add(index);
          } else if (!fromSymlink && index === last) {
            // If ** is last, add to results
            if (!this.#results.has(entryPath) &&
                (!finiteDepth ?
                  this.#results.add(entryPath) :
                  await this.#addResultAsync(entryPath))) {
              yield this.#withFileTypes ? entry : entryPath;
            }
          }

          // Any pattern after ** is also a potential pattern
          // so we can already test it here
          if (nextMatches && nextIndex === last && !isLast) {
            // If next pattern is the last one, add to results
            if (!this.#results.has(entryPath) &&
                (!finiteDepth ?
                  this.#results.add(entryPath) :
                  await this.#addResultAsync(entryPath))) {
              yield this.#withFileTypes ? entry : entryPath;
            }
          } else if (nextMatches && entryIsDirectory) {
            // Pattern matched, meaning two patterns forward
            // are also potential patterns
            // e.g **/b/c when entry is a/b - add c to potential patterns
            subPatterns.add(index + 2);
          }
          if ((nextMatches || pattern.at(0) === '.') &&
           entryIsDirectory && !fromSymlink) {
            // If pattern after ** matches, or pattern starts with "."
            // and entry is a directory, add to potential patterns
            subPatterns.add(nextIndex);
          }

          if (!this.#followSymlinks && entry.isSymbolicLink()) {
            nSymlinks.add(index);
          }

          if (next === '..' && entryIsDirectory) {
            // In case pattern is "**/..",
            // both parent and current directory should be added to the queue
            // if this is the last pattern, add to results instead
            const parent = join(path, '..');
            if (nextIndex < last) {
              if (!this.#subpatterns.has(path) && !this.#cache.seen(path, pattern, nextIndex + 1)) {
                this.#subpatterns.set(path, [pattern.child(new SafeSet<number>().add(nextIndex + 1))]);
              }
              if (!this.#subpatterns.has(parent) && !this.#cache.seen(parent, pattern, nextIndex + 1)) {
                this.#subpatterns.set(parent, [pattern.child(new SafeSet<number>().add(nextIndex + 1))]);
              }
            } else {
              if (!this.#cache.seen(path, pattern, nextIndex)) {
                this.#cache.add(path, pattern.child(new SafeSet<number>().add(nextIndex)));
                if (!this.#results.has(path)) {
                  if (!finiteDepth ?
                    this.#results.add(path) :
                    await this.#addResultAsync(path)) {
                    yield this.#withFileTypes ? this.#cache.statSync(fullpath) : path;
                  }
                }
              }
              if (!this.#cache.seen(path, pattern, nextIndex) || !this.#cache.seen(parent, pattern, nextIndex)) {
                this.#cache.add(parent, pattern.child(new SafeSet<number>().add(nextIndex)));
                if (!this.#results.has(parent)) {
                  if (!finiteDepth ?
                    this.#results.add(parent) :
                    await this.#addResultAsync(parent)) {
                    yield this.#withFileTypes ? this.#cache.statSync(join(this.#root, parent)) : parent;
                  }
                }
              }
            }
          }
        }
        if (typeof current === 'string') {
          if (pattern.test(index, entry.name as string) && index !== last) {
            // If current pattern matches entry name
            // the next pattern is a potential pattern
            subPatterns.add(nextIndex);
          } else if (current === '.' && pattern.test(nextIndex, entry.name as string)) {
            // If current pattern is ".", proceed to test next pattern
            if (nextIndex === last) {
              if (!this.#results.has(entryPath)) {
                if (!finiteDepth ?
                  this.#results.add(entryPath) :
                  await this.#addResultAsync(entryPath)) {
                  yield this.#withFileTypes ? entry : entryPath;
                }
              }
            } else {
              subPatterns.add(nextIndex + 1);
            }
          }
        }
        if (typeof current === 'object' && pattern.test(index, entry.name as string)) {
          // If current pattern is a regex that matches entry name (e.g *.js)
          // add next pattern to potential patterns, or to results if it's the last pattern
          if (index === last) {
            if (!this.#results.has(entryPath)) {
              if (!finiteDepth ?
                this.#results.add(entryPath) :
                await this.#addResultAsync(entryPath)) {
                yield this.#withFileTypes ? entry : entryPath;
              }
            }
          } else if (entryIsDirectory) {
            subPatterns.add(nextIndex);
          }
        }
      }
      if (subPatterns.size > 0) {
        // If there are potential patterns, add to queue
        this.#addSubpattern(entryPath, pattern.child(subPatterns, nSymlinks, nextRealpaths));
      }
    }
  }
}

const kGlobPatternCacheLimit = 250;
const patternFnCache = new SafeMap<string, Minimatch>();

function matchGlobPattern(path: string, pattern: string, windows: boolean = isWindows): boolean {
  validateString(path, 'path');
  validateString(pattern, 'pattern');

  const cacheKey = `${windows ? 'win32' : 'posix'}:${pattern}`;
  let matcher: Minimatch;
  if (patternFnCache.has(cacheKey)) {
    matcher = patternFnCache.get(cacheKey) as Minimatch;
  } else {
    matcher = createMatcher(pattern, {
      kEmptyObject,
      platform: windows ? 'win32' : 'posix',
    } as MinimatchOptions);
    patternFnCache.set(cacheKey, matcher);

    if (patternFnCache.size >= kGlobPatternCacheLimit) {
      patternFnCache.delete(patternFnCache.keys().next().value as string);
    }
  }

  return matcher.match(path);
}

const mod = {
  __proto__: null,
  Glob,
  createMatcher,
  matchGlobPattern,
};
export { Glob, createMatcher, matchGlobPattern };
export default mod;
export { mod as 'module.exports' };
