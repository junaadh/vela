// `vela:build_run`: does what a build file says, in the `vela` that evaluated it.

import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, globSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { delimiter, dirname, isAbsolute, join, relative, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { declarable, isManifest, load, plan } from 'vela:build';
import type { Asked, Generator, Plan, StepGiven, Task } from 'vela:build';
import { takeDependencies } from 'vela:node/process';

const {
  ArrayIsArray,
  ArrayPrototypeFilter,
  ArrayPrototypeJoin,
  ArrayPrototypeMap,
  ArrayPrototypePush,
  ArrayPrototypeSlice,
  ArrayPrototypeSort,
  Error,
  JSONParse,
  JSONStringify,
  NumberIsFinite,
  ObjectEntries,
  ObjectGetPrototypeOf,
  ObjectIs,
  ObjectKeys,
  ObjectPrototype,
  RegExpPrototypeExec,
  SafeMap,
  SafeSet,
  String,
  StringPrototypeIncludes,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  StringPrototypeSplit,
  StringPrototypeStartsWith,
  encodeURIComponent,
} = primordials;

/** What `cli/build.rs` asks of the build file of one package. */
export interface Request extends Asked {
  readonly folder: string;
  /** Where the outcome is written. */
  readonly answer: string;
  readonly version: string;
  /** PATH of a step: the package's `node_modules/.bin` folders first. */
  readonly path: string;
  /** The declarations of Vela's own modules, for editors. */
  readonly types: string;
  /** Of the packages built before: the main file of each library without a runtime, and what is read for it. */
  readonly standIns: readonly StandIn[];
}

type StandIn = readonly [string, string];

/** And is told. */
export interface Outcome {
  readonly problems: readonly string[];
  readonly code: number;
  /** The steps there are. */
  readonly steps: readonly string[];
  /** By step, what one that needs it puts in its key. */
  readonly stamps: Readonly<Record<string, string>>;
  /** Those of the packages before, and this one's. */
  readonly standIns: readonly StandIn[];
}

/** A file and the hash of its content. */
type Hashed = [string, string];
/** What a function read, to see whether it would read the same. */
type Read = { read: string; hash: string } | { glob: readonly string[]; found: Hashed[] };

/** What is kept of a step that ran, in `.vela/cache`. */
interface Kept {
  key: string;
  reads: Read[];
  outputs: Hashed[];
  /** What a step that needs this one puts in its own key. */
  stamp: string;
}

/** A step or executable that could not be done, and why. */
class Failed extends Error {
  readonly code: number;
  constructor(message: string, code = 1) {
    super(message);
    this.code = code;
  }
}

const MAGIC = /[*?[{]/;

const hash = (content: string | Uint8Array): string => createHash('sha256').update(content).digest('hex') as string;

/** A file's hash, or a text that is none. */
const hashed = (path: string): string => {
  try {
    return hash(readFileSync(path) as Uint8Array);
  } catch {
    return 'absent';
  }
};

const isFolder = (path: string): boolean => statSync(path, { throwIfNoEntry: false })?.isDirectory() === true;

const packages = new SafeMap<string, boolean>();

/** Whether `folder` is a package of its own: one with a name, or a build file. */
function isPackage(folder: string): boolean {
  let is = packages.get(folder);
  if (is === undefined) {
    is = false;
    try {
      const manifest = JSONParse(readFileSync(join(folder, 'package.json'), 'utf8') as string) as
        { name?: unknown; vela?: { build?: unknown } } | null;
      is = manifest?.name !== undefined || manifest?.vela?.build !== undefined;
    } catch {
      // None, or one that says nothing.
    }
    packages.set(folder, is);
  }
  return is;
}

/** Whether a package inside this one holds `path`, one below what `pattern` names before any wildcard. */
function held(path: string, pattern: string): boolean {
  const parts = StringPrototypeSplit(path, '/');
  const named = StringPrototypeSplit(pattern, '/');
  let fixed = 0;
  while (fixed < named.length && RegExpPrototypeExec(MAGIC, named[fixed]!) === null) fixed++;
  let folder = '';
  for (let i = 0; i < parts.length; i++) {
    folder = folder === '' ? parts[i]! : `${folder}/${parts[i]}`;
    if (i >= fixed && isPackage(folder)) return true;
  }
  return false;
}

/** The files of a folder, and of those in it. Unless `whole`, not those of packages of their own. */
function inside(folder: string, files: SafeSet<string>, whole: boolean): void {
  const names = readdirSync(folder) as string[];
  for (let i = 0; i < names.length; i++) {
    const name = names[i]!;
    if (name === 'node_modules' || name === '.vela' || name === '.git') continue;
    const path = join(folder, name);
    if (isFolder(path)) {
      if (whole || !isPackage(path)) inside(path, files, whole);
    } else files.add(path);
  }
}

/** What matches `pattern`, a path or a glob. */
function matches(pattern: string, whole: boolean): string[] {
  if (RegExpPrototypeExec(MAGIC, pattern) === null) return existsSync(pattern) ? [relative('.', pattern) || '.'] : [];
  const dependencies = StringPrototypeIncludes(pattern, 'node_modules');
  const found = globSync(pattern, { exclude: (path: string) => !dependencies && StringPrototypeIncludes(path, 'node_modules') }) as string[];
  // `**` stops at the folder of a package inside this one.
  if (whole || !StringPrototypeIncludes(pattern, '**')) return found;
  return ArrayPrototypeFilter(found, (path: string) => !held(path, pattern));
}

/** The files that the patterns name, sorted: a folder stands for all in it. `whole` is for what a
 * step writes, which is its own also where it is a package. */
function files(patterns: readonly string[], whole = false): string[] {
  const found = new SafeSet<string>();
  for (let i = 0; i < patterns.length; i++) {
    const paths = matches(patterns[i]!, whole);
    for (let j = 0; j < paths.length; j++) {
      if (isFolder(paths[j]!)) inside(paths[j]!, found, whole);
      else found.add(paths[j]!);
    }
  }
  return ArrayPrototypeSort([...found]);
}

const withHashes = (paths: readonly string[]): Hashed[] =>
  ArrayPrototypeMap(paths, (path: string): Hashed => [path, hashed(path)]);

/** `glob` and `read` of a function of the build file, which tell `seen` of what they read. */
function reading(seen: (read: Read) => void, own: SafeSet<string>, from: string): Pick<StepGiven, 'glob' | 'read'> {
  const placed = (path: string): string => from === '' ? path : relative('.', resolve(from, path));
  return {
    glob: async (pattern) => {
      const patterns = ArrayPrototypeMap(typeof pattern === 'string' ? [pattern] : pattern, placed);
      const found = files(patterns);
      seen({ glob: patterns, found: withHashes(ArrayPrototypeFilter(found, (path: string) => !own.has(path))) });
      return from === '' ? found : ArrayPrototypeMap(found, (path: string) => relative(from, path));
    },
    read: async (path) => {
      const at = placed(path);
      try {
        return readFileSync(at, 'utf8') as string;
      } finally {
        // Also when there is no such file: a step that goes on without it runs again when there is.
        seen({ read: at, hash: hashed(at) });
      }
    },
  };
}

/** Whether a function would read what it read before. */
function unchanged(reads: readonly Read[], own: SafeSet<string>): boolean {
  for (let i = 0; i < reads.length; i++) {
    const read = reads[i]!;
    if ('read' in read) {
      if (hashed(read.read) !== read.hash) return false;
    } else {
      const found = withHashes(ArrayPrototypeFilter(files(read.glob), (path: string) => !own.has(path)));
      if (JSONStringify(found) !== JSONStringify(read.found)) return false;
    }
  }
  return true;
}

/** Writes a file in a folder git does not see. One that is as it was stays, so that nothing which
 * watches it runs again. */
function generated(path: string, text: string): void {
  if (existsSync(path) && readFileSync(path, 'utf8') === text) return;
  own(dirname(path));
  writeFileSync(path, text);
}

/** Makes a folder of `.vela`. */
function own(folder: string): void {
  mkdirSync(folder, { recursive: true });
  if (!existsSync('.vela/.gitignore')) writeFileSync('.vela/.gitignore', '*\n');
}

/** Why `value` is not JSON, from `at`: `undefined` if it is. */
function notJson(value: unknown, at: string, above: SafeSet<object>): string | undefined {
  if (value === null || typeof value === 'boolean' || typeof value === 'string') return undefined;
  if (typeof value === 'number') return NumberIsFinite(value) ? undefined : at;
  if (typeof value !== 'object' || above.has(value)) return at;
  const list = ArrayIsArray(value);
  const prototype = ObjectGetPrototypeOf(value);
  if (!list && prototype !== ObjectPrototype && prototype !== null) return at;
  above.add(value);
  const keys = list ? undefined : ObjectKeys(value);
  const length = keys === undefined ? (value as unknown[]).length : keys.length;
  for (let i = 0; i < length; i++) {
    const key = keys === undefined ? i : keys[i]!;
    const wrong = notJson((value as Record<string, unknown>)[key], keys === undefined ? `${at}[${key}]` : `${at}.${key}`, above);
    if (wrong !== undefined) return wrong;
  }
  above.delete(value);
  return undefined;
}

/** JSON as JavaScript, which it is but for one name: `"__proto__":` in an object sets its prototype.
 * A quote in a text is after a backslash, so only a name matches. */
function literal(value: unknown): string {
  let text = JSONStringify(value) as string;
  const before = ['{', ','];
  for (let i = 0; i < before.length; i++) {
    text = ArrayPrototypeJoin(StringPrototypeSplit(text, `${before[i]}"__proto__":`), `${before[i]}["__proto__"]:`);
  }
  return text;
}

async function generate(name: string, make: Generator, given: StepGiven): Promise<void> {
  const at = `generate['${name}']`;
  let made: unknown;
  try {
    made = await make(given);
  } catch (error) {
    throw new Failed(`${at}: ${describe(error)}`);
  }
  if (typeof made !== 'object' || made === null || ArrayIsArray(made)) throw new Failed(`${at} did not return an object`);
  const entries = ObjectEntries(made as Record<string, unknown>);
  let text = '// Made by `vela build` from generate in build.ts.\n';
  for (let i = 0; i < entries.length; i++) {
    const field = entries[i]![0];
    if (!declarable(field)) throw new Failed(`${at}.${field}: a module cannot export this name`);
    const wrong = notJson(entries[i]![1], `${at}.${field}`, new SafeSet());
    if (wrong !== undefined) throw new Failed(`${wrong} is not a JSON value`);
    text += `export const ${field} = ${literal(entries[i]![1])};\n`;
  }
  generated(`.vela/gen/${StringPrototypeSlice(name, 1)}.ts`, entries.length === 0 ? `${text}export {};\n` : text);
}

const describe = (error: unknown): string =>
  error instanceof Error ? String(error.stack ?? error.message) : String(error);

/** The variables a step sees. */
function environment(names: readonly string[], path: string): Record<string, string> {
  const seen: Record<string, string> = { PATH: path };
  // What a `vela build` of the step's own must not wait for.
  const all = ['HOME', 'TMPDIR', 'VELA_BUILDING', ...names];
  for (let i = 0; i < all.length; i++) {
    const value = process.env[all[i]!];
    if (value !== undefined && all[i] !== 'PATH') seen[all[i]!] = value;
  }
  return seen;
}

/** Runs `action` with no variables but `seen`. */
async function withOnly(seen: Record<string, string>, action: () => unknown): Promise<void> {
  const all = { ...process.env };
  const set = (values: Record<string, string | undefined>): void => {
    const there = ObjectKeys(process.env);
    for (let i = 0; i < there.length; i++) delete process.env[there[i]!];
    const entries = ObjectEntries(values);
    for (let i = 0; i < entries.length; i++) process.env[entries[i]![0]] = entries[i]![1];
  };
  set(seen);
  try {
    await action();
  } finally {
    set(all);
  }
}

/** Runs a command in the package's folder, its output with the build's. */
function command(program: string, args: readonly string[], env: Record<string, string | undefined>, at: string): void {
  const ran = spawnSync(program, args, { env, stdio: 'inherit' });
  if (ran.error !== undefined) throw new Failed(`${at}: cannot run ${program}: ${ran.error.message}`);
  if (ran.signal !== null) throw new Failed(`${at}: ${program} was ended by ${ran.signal}`);
  if (ran.status !== 0) throw new Failed(`${at}: ${program} ended with code ${ran.status}`);
}

/** One run of the plan. */
class Run {
  /** The build file and the files it imports: part of what a function is. */
  readonly sources: Hashed[];
  /** The files loaded since, by functions. */
  readonly later: string[] = [];
  private readonly known = new SafeSet<string>();
  /** By task, what a step that needs it puts in its key. */
  readonly stamps = new SafeMap<Task, string>();
  readonly standIns: StandIn[] = [];

  constructor(readonly request: Request, readonly plan: Plan) {
    this.known.add(resolve(request.file));
    this.loaded();
    this.sources = withHashes(ArrayPrototypeSort([...this.known]));
    this.later.length = 0;
  }

  /** Takes note of the files loaded since the last time, and gives those of this run's functions. */
  loaded(): string[] {
    const made = `${resolve('.vela')}/`;
    const loaded = takeDependencies();
    for (let i = 0; i < loaded.length; i++) {
      const path = loaded[i]!;
      if (!isAbsolute(path) || StringPrototypeStartsWith(path, made) || this.known.has(path)) continue;
      this.known.add(path);
      ArrayPrototypePush(this.later, path);
    }
    return this.later;
  }

  given(seen: (read: Read) => void, written: SafeSet<string>, from: string): StepGiven {
    return { ...reading(seen, written, from), ...this.plan.given, options: this.plan.values };
  }

  /** Has the dependency run a step, unless it need not. */
  external(task: Task & { kind: 'external' }): void {
    const asked = JSONParse(readFileSync(task.of.request, 'utf8') as string) as Request;
    const file = `${task.of.request}.${encodeURIComponent(task.step)}`;
    const answer = `${file}.answer`;
    writeFileSync(file, JSONStringify({ ...asked, answer, names: [task.step], dependency: true }));
    const building = process.env.VELA_BUILDING;
    const env = {
      ...process.env,
      WATCH_REPORT_DEPENDENCIES: '1',
      VELA_BUILDING: building === undefined ? asked.folder : `${building}${delimiter}${asked.folder}`,
    };
    const code = `import { main } from 'vela:build_run'; await main(${JSONStringify(file)});`;
    const ran = spawnSync(process.execPath, ['--input-type=module', '-e', code], { cwd: asked.folder, env, stdio: 'inherit' });
    // It said why.
    if (ran.status !== 0 || !existsSync(answer)) throw new Failed('', ran.status || 1);
    const outcome = JSONParse(readFileSync(answer, 'utf8') as string) as Outcome;
    if (outcome.problems.length > 0) {
      throw new Failed(`${task.of.name}: ${ArrayPrototypeJoin(outcome.problems, '\n')}`, outcome.code);
    }
    if (outcome.code !== 0) throw new Failed('', outcome.code);
    this.stamps.set(task, outcome.stamps[task.step]!);
  }

  async step(task: Task & { kind: 'step' }): Promise<void> {
    const at = `steps.${task.name}`;
    const kept = `.vela/cache/${encodeURIComponent(task.name)}.json`;
    const run = task.run;
    const written = new SafeSet<string>(files(task.outputs, true));
    const env = environment(task.env, this.request.path);
    const key = hash(JSONStringify([
      this.request.version,
      typeof run === 'function'
        ? [this.sources, this.plan.given, this.plan.values]
        : run,
      task.outputs,
      withHashes(ArrayPrototypeFilter(files(task.inputs), (path: string) => !written.has(path))),
      ArrayPrototypeMap(task.env, (name: string) => [name, env[name] ?? null]),
      ArrayPrototypeMap(task.after, (other: Task) => [other.name, this.stamps.get(other)]),
    ]));

    // A step that says nothing of what it writes cannot be seen to have done it.
    if (task.outputs.length > 0 && existsSync(kept)) {
      let before: Kept | undefined;
      try {
        before = JSONParse(readFileSync(kept, 'utf8') as string) as Kept;
      } catch {
        // Cut short, so the step runs.
      }
      if (before?.key === key && unchanged(before.reads, written)
        && JSONStringify(before.outputs) === JSONStringify(withHashes(files(task.outputs, true)))) {
        process.stdout.write(`${task.name}: skipped, nothing changed\n`);
        this.stamps.set(task, before.stamp);
        return;
      }
    }
    rmSync(kept, { force: true });

    const reads: Read[] = [];
    if (typeof run === 'function') {
      try {
        await withOnly(env, () => run(this.given((read) => ArrayPrototypePush(reads, read), written, task.from)));
      } catch (error) {
        throw new Failed(`${at}: ${describe(error)}`);
      }
      // A module is loaded once, so each may use what an earlier one loaded.
      const loaded = this.loaded();
      for (let i = 0; i < loaded.length; i++) ArrayPrototypePush(reads, { read: loaded[i]!, hash: hashed(loaded[i]!) });
    } else {
      command(run[0]!, ArrayPrototypeSlice(run, 1), env, at);
    }

    for (let i = 0; i < task.outputs.length; i++) {
      if (matches(task.outputs[i]!, true).length === 0) throw new Failed(`${at} did not write ${task.outputs[i]}`);
    }
    const stamp = hash(JSONStringify([key, reads]));
    this.stamps.set(task, stamp);
    if (task.outputs.length === 0) return;
    own('.vela/cache');
    const record: Kept = { key, reads, outputs: withHashes(files(task.outputs, true)), stamp };
    writeFileSync(kept, JSONStringify(record));
  }

  executable(task: Task & { kind: 'executable' }): void {
    mkdirSync(dirname(task.output), { recursive: true });
    if (task.bare !== null) {
      const { main, output, conditions, bare } = task;
      const ran = spawnSync(process.execPath, ['bare-executable', JSONStringify({ main, output, conditions, ...bare })], { stdio: 'inherit' });
      if (ran.status !== 0) throw new Failed('', ran.status ?? 1);
      this.stamps.set(task, hashed(task.output));
      return;
    }
    const args = ['build', '--output', task.output];
    for (let i = 0; i < task.include.length; i++) ArrayPrototypePush(args, `--include=${task.include[i]}`);
    for (let i = 0; i < task.conditions.length; i++) ArrayPrototypePush(args, `--conditions=${task.conditions[i]}`);
    if (task.nodeOptions !== null) ArrayPrototypePush(args, `--node-options=${task.nodeOptions}`);
    if (task.native) ArrayPrototypePush(args, task.native === 'only' ? '--native=only' : '--native');
    if (task.whole) ArrayPrototypePush(args, '--link-whole');
    for (let i = 0; i < this.standIns.length; i++) ArrayPrototypePush(args, '--stand-in', this.standIns[i]![0], this.standIns[i]![1]);
    // A release leaves out what the options make unreachable.
    if (this.plan.given.mode === 'release') ArrayPrototypePush(args, '--constant-options');
    // A path, and so not the name of an executable, whatever is there.
    ArrayPrototypePush(args, '--', isAbsolute(task.main) ? task.main : `./${task.main}`);
    const ran = spawnSync(process.execPath, args, { stdio: 'inherit' });
    // It said why.
    if (ran.status !== 0) throw new Failed('', ran.status ?? 1);
    this.stamps.set(task, hashed(task.output));
  }

  async native(task: Task & { kind: 'native' }): Promise<void> {
    const { name, types, module, optimize, library } = task;
    const asked = library === undefined ? ['native-module', JSONStringify({ name, types, module, ...optimize })]
      : ['library-module', JSONStringify({ ...library, constants: await constants(library.main) })];
    const ran = spawnSync(process.execPath, asked, { stdio: 'inherit' });
    // It said why.
    if (ran.status !== 0) throw new Failed('', ran.status ?? 1);
    // The module names its functions and its library, which changes with what is in it.
    const folder = `.vela/native/${StringPrototypeSlice(name, 1)}`;
    if (library !== undefined) ArrayPrototypePush(this.standIns, [resolve(library.main), resolve('.vela/gen/library.standin.js')]);
    this.stamps.set(task, hash(JSONStringify(withHashes(files([`${folder}/lib*`, `.vela/gen/${StringPrototypeSlice(name, 1)}.js`])))));
  }

  async all(): Promise<void> {
    // A `package.json` alone has nothing made for it but its programs.
    if (!isManifest(this.request.file)) {
      own('.vela/gen');
      // Before any step, so that one can check the program's types.
      generated('.vela/types/vela.d.ts', this.request.types);
    }
    const { tasks, generate: modules, generateAt, options } = this.plan;
    if (options !== null) generated('.vela/gen/options.ts', options);
    for (let i = 0; i <= tasks.length; i++) {
      if (i === generateAt) {
        for (let j = 0; j < modules.length; j++) {
          await generate(modules[j]![0], modules[j]![1], this.given(() => {}, new SafeSet(), modules[j]![2]));
        }
      }
      const task = tasks[i];
      if (task === undefined) break;
      if (task.kind === 'step') await this.step(task);
      else if (task.kind === 'native') await this.native(task);
      else if (task.kind === 'external') this.external(task);
      else this.executable(task);
    }
  }
}

/** What a library without a runtime exports besides functions: numbers, true and false, as JavaScript. It does
 * nothing when it is loaded, as nothing outside functions can. */
async function constants(main: string): Promise<[string, string][]> {
  const made: [string, string][] = [];
  let exported: [string, unknown][];
  try {
    exported = ObjectEntries(await import(pathToFileURL(resolve(main)).href) as Record<string, unknown>);
  } catch {
    // What is wrong with it is told when it is compiled.
    return made;
  }
  for (let i = 0; i < exported.length; i++) {
    const { 0: name, 1: value } = exported[i]!;
    if (typeof value === 'number' || typeof value === 'boolean') ArrayPrototypePush(made, [name, ObjectIs(value, -0) ? '-0' : `${value}`]);
    else if (typeof value === 'bigint') ArrayPrototypePush(made, [name, `${value}n`]);
  }
  return made;
}

/** Does what `build`, the default export of the build file, says and `request` asks for. */
async function run(build: unknown, request: Request): Promise<Outcome> {
  const made = await plan(build, request);
  const stamps: Record<string, string> = {};
  const run = new Run(request, made);
  for (let i = 0; i < request.standIns.length; i++) ArrayPrototypePush(run.standIns, request.standIns[i]!);
  const outcome = (problems: readonly string[], code: number): Outcome =>
    ({ problems, code, steps: made.steps, stamps, standIns: run.standIns });
  if (made.problems.length > 0) return outcome(made.problems, 1);
  try {
    await run.all();
  } catch (error) {
    if (!(error instanceof Failed)) throw error;
    return outcome(error.message === '' ? [] : [error.message], error.code);
  }
  run.stamps.forEach((stamp: string, task: Task) => {
    if (task.kind === 'step') stamps[task.name] = stamp;
  });
  return outcome([], 0);
}

/** What the `vela` of a package runs: does what the file `asked` says of its build file. */
export async function main(asked: string): Promise<void> {
  // Not for what is started from here.
  delete process.env.WATCH_REPORT_DEPENDENCIES;
  const request = JSONParse(readFileSync(asked, 'utf8') as string) as Omit<Request, 'target'>;
  const target = { os: process.platform, arch: process.arch };
  const build = await load(request.file);
  writeFileSync(request.answer, JSONStringify(await run(build, { ...request, target })));
}

const exported = { main };
export { exported as 'module.exports' };
export default exported;
