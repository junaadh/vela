// `vela:build`: what a package's build.ts says of how it is built, and `vela build` reads.
// `vela:build_run` does what it says.

import { readFileSync } from 'node:fs';
import { matchesGlob, relative, resolve } from 'node:path';

const {
  ArrayIsArray,
  ArrayPrototypeFilter,
  ArrayPrototypeIncludes,
  ArrayPrototypeJoin,
  ArrayPrototypeMap,
  ArrayPrototypePush,
  ArrayPrototypeSome,
  JSONParse,
  JSONStringify,
  Number,
  NumberIsFinite,
  ObjectCreate,
  ObjectEntries,
  ObjectKeys,
  RegExpPrototypeExec,
  SafeMap,
  SafeSet,
  StringPrototypeIndexOf,
  StringPrototypeSlice,
  StringPrototypeStartsWith,
  StringPrototypeTrim,
} = primordials;

/** An option by its default, which says its type; a list is of the texts it can be, the default first. */
export type Option = boolean | number | string | readonly [string, ...string[]];
export type Options = Readonly<Record<string, Option>>;
/** What an option can be when the build runs. */
export type Value<O> =
  O extends readonly (infer Text)[] ? Text
    : O extends boolean ? boolean
      : O extends number ? number
        : O extends string ? string : never;
export type Values<O extends Options> = { readonly [Name in keyof O]: Value<O[Name]> };

export interface Given {
  /** `release` with `--release`. */
  readonly mode: 'dev' | 'release';
  /** The system the build is for. */
  readonly target: { readonly os: string; readonly arch: string };
}

/** What a function of a build file is given. */
export interface StepGiven extends Given {
  /** The files that match, from the package's folder. A step that used it runs again when they change. */
  readonly glob: (pattern: string | readonly string[]) => Promise<string[]>;
  /** A file's text. A step that used it runs again when it changes. */
  readonly read: (path: string) => Promise<string>;
  readonly options: Readonly<Record<string, boolean | number | string>>;
}

/** `N` is the names of the steps and executables, which `needs` can say. */
export interface Step<N extends string = string> {
  /** A command, run without a shell, or a function. */
  readonly run: readonly string[] | ((given: StepGiven) => unknown);
  /** Files, folders and globs that the step reads. */
  readonly inputs?: readonly string[];
  /** What it writes. A step without any runs each time. */
  readonly outputs?: readonly string[];
  /** Variables it sees besides PATH, HOME and TMPDIR. */
  readonly env?: readonly string[];
  /** What it waits for that the files do not show. */
  readonly needs?: readonly NoInfer<N>[];
}

export interface Executable<N extends string = string> {
  /** The program's main file. As all paths here, from the package's folder. */
  readonly main: string;
  /** Where the executable is written: `dist/` and its name unless given. */
  readonly output?: string;
  /** Files and folders that the program finds by a computed name. */
  readonly include?: readonly string[];
  /** Conditions for the `exports` of packages, here and when the program runs. */
  readonly conditions?: readonly string[];
  /** Options the program always runs with, as in NODE_OPTIONS. */
  readonly nodeOptions?: string;
  /** What it waits for that the files do not show. */
  readonly needs?: readonly NoInfer<N>[];
}

/** How C is compiled: `-O0`, `-O3` or `-Os`. */
export type Level = 'none' | 'speed' | 'size';

export interface Optimize {
  /** `whole` links the runtime, the machine code and the C into one executable. `separate` if not said. */
  readonly link?: 'whole' | 'separate';
  /** Make machine code when building: in release unless said otherwise. */
  readonly native?: boolean;
  /** For C: `speed` in release and `none` otherwise, unless said here. */
  readonly level?: Level;
  /** Optimize a C library as a whole. */
  readonly lto?: boolean;
  /** Leave the names out of C libraries that only a debugger reads. */
  readonly strip?: boolean;
}

export interface Link {
  readonly libraries?: readonly string[];
  /** Apple's, by name; or one of your own. */
  readonly frameworks?: readonly (string | { readonly name: string; readonly path?: string; readonly weak?: boolean })[];
  /** Packages that `pkg-config` knows. */
  readonly pkgConfig?: readonly string[];
  readonly objects?: readonly string[];
  readonly searchPaths?: readonly string[];
  /** A linker script, on Linux. */
  readonly script?: string;
  readonly args?: readonly string[];
}

/** What of a C library can differ by system. */
export interface NativePart {
  readonly header?: string;
  /** `.c` and `.m` files; a file's name can have `*`. */
  readonly sources?: readonly string[];
  readonly link?: Link;
  readonly level?: Level;
  readonly lto?: boolean;
  readonly strip?: boolean;
  /** For the C compiler. */
  readonly flags?: readonly string[];
}

/** A C library that the program calls. The `types` of its name in package.json's `imports` are its functions. */
export interface Native<N extends string = string> extends NativePart {
  /** What it waits for that the files do not show, as a step that writes a header. */
  readonly needs?: readonly NoInfer<N>[];
  readonly macos?: NativePart;
  readonly linux?: NativePart;
}

/** A module's exports: the fields of what it returns, as JSON. */
export type Generator = (given: StepGiven) => unknown;

/** What is built. */
export interface Parts<S extends string = string, E extends string = string> {
  readonly steps?: Readonly<Record<S, Step<S | E>>>;
  /** By the name the program imports, which starts with `#`: written to `.vela/gen`. */
  readonly generate?: Readonly<Record<`#${string}`, Generator>>;
  readonly executables?: Readonly<Record<E, Executable<S | E>>>;
  /** C libraries, by the name the program imports. */
  readonly native?: Readonly<Record<`#${string}`, Native<S | E>>>;
  readonly optimize?: Optimize;
}

export interface Build<O extends Options = Options, S extends string = string, E extends string = string> extends Parts<S, E> {
  /** What `--set name=value` can say. The program has the values from `#options`. */
  readonly options?: O;
  /** The parts that depend on the options, the mode or the system. */
  readonly build?: (given: Values<O> & Given) => Parts<S, E> | Promise<Parts<S, E>>;
}

/** Says how a package is built: the default export of its build.ts. */
export function defineBuild<const O extends Options = Record<never, never>, S extends string = never, E extends string = never>(
  build: Build<O, S, E>,
): Build<O, S, E> {
  return build;
}

/** What the command line asks for. */
export interface Asked {
  readonly release: boolean;
  /** `name=value`, or the name of an option that is on or off. */
  readonly set: readonly string[];
  /** The executables to make, and the steps of `--step`; all if neither names one. */
  readonly names: readonly string[];
  readonly steps: readonly string[];
  /** Options, generated modules and steps, and no executable. */
  readonly prepare: boolean;
  readonly target: Given['target'];
}

export interface PlannedStep {
  readonly kind: 'step';
  readonly name: string;
  readonly run: readonly string[] | ((given: StepGiven) => unknown);
  readonly inputs: readonly string[];
  readonly outputs: readonly string[];
  readonly env: readonly string[];
}

export interface PlannedExecutable {
  readonly kind: 'executable';
  readonly name: string;
  readonly main: string;
  readonly output: string;
  readonly include: readonly string[];
  readonly conditions: readonly string[];
  readonly nodeOptions: string | null;
  readonly native: boolean;
  /** `optimize.link` is `whole`. */
  readonly whole: boolean;
}

export interface PlannedNative {
  readonly kind: 'native';
  readonly name: string;
  /** The `.d.ts` of its functions. */
  readonly types: string;
  readonly module: Fields;
  readonly optimize: { readonly level: unknown; readonly lto: unknown; readonly strip: unknown };
  /** The files that are said to go into it. */
  readonly reads: readonly string[];
}

export type Task = (PlannedStep | PlannedExecutable | PlannedNative) & {
  readonly needs: readonly string[];
  /** The tasks it waits for, filled in when all are read. */
  after: Task[];
};

/** What `vela build` does then. */
export interface Plan {
  /** What is wrong with the build file. Nothing is done if there is any. */
  problems: string[];
  /** The text of `#options`, if there are options. */
  options: string | null;
  values: Readonly<Record<string, boolean | number | string>>;
  generate: (readonly [string, Generator])[];
  /** What to do, each after what it waits for. */
  tasks: Task[];
  /** The task before which the modules are generated; the number of tasks if after them all. */
  generateAt: number;
  given: Given;
}

type Fields = Record<string, unknown>;

const isFields = (value: unknown): value is Fields =>
  typeof value === 'object' && value !== null && !ArrayIsArray(value);
const isTexts = (value: unknown): value is string[] => {
  if (!ArrayIsArray(value)) return false;
  for (let i = 0; i < value.length; i++) {
    if (typeof value[i] !== 'string') return false;
  }
  return true;
};
const listed = (names: readonly string[]): string => ArrayPrototypeJoin(names, ', ');

const PARTS = ['steps', 'generate', 'native', 'executables', 'optimize'];
/** Designed, and refused until they are built, so that none is passed over in silence. */
const LATER = ['extends'];
const NATIVE = ['header', 'sources', 'link', 'level', 'lto', 'strip', 'flags'];
const LINK = ['libraries', 'frameworks', 'pkgConfig', 'objects', 'searchPaths', 'script', 'args'];
const LEVELS = ['none', 'speed', 'size'];
/** Names a module cannot declare, or that the build is given besides the options. */
const TAKEN = /^(?:mode|target|await|break|case|catch|class|const|continue|debugger|default|delete|do|else|enum|export|extends|false|finally|for|function|if|implements|import|in|instanceof|interface|let|new|null|package|private|protected|public|return|static|super|switch|this|throw|true|try|typeof|var|void|while|with|yield|eval|arguments)$/;
const NAME = /^[A-Za-z_$][\w$]*$/;
/** A module's name, which is also the path it is written to. */
const MODULE = /^#[\w-]+(?:\/[\w-]+)*$/;
const MAGIC = /[*?[{]/;

/** Whether a module can declare `name`. */
export const declarable = (name: string): boolean =>
  RegExpPrototypeExec(NAME, name) !== null && (RegExpPrototypeExec(TAKEN, name) === null || name === 'mode' || name === 'target');

/** A path or glob as it is compared: from the package's folder. */
const clean = (path: string): string => relative(process.cwd(), resolve(path));

/** Whether what is written to `output` is read by who reads `pattern`, either a file, a folder or a glob. */
export function covers(output: string, pattern: string): boolean {
  const from = clean(output);
  const to = clean(pattern);
  return to === '' || from === to
    || StringPrototypeStartsWith(to, `${from}/`) || StringPrototypeStartsWith(from, `${to}/`)
    || (RegExpPrototypeExec(MAGIC, to) !== null && matchesGlob(from, to))
    || (RegExpPrototypeExec(MAGIC, from) !== null && matchesGlob(to, from));
}

const overlaps = (outputs: readonly string[], patterns: readonly string[]): boolean =>
  ArrayPrototypeSome(outputs, (output: string) => ArrayPrototypeSome(patterns, (pattern: string) => covers(output, pattern)));

/** Reads a build file's objects, and keeps what is wrong with them. */
class Reader {
  readonly problems: string[] = [];

  wrong(problem: string): void {
    ArrayPrototypePush(this.problems, problem);
  }

  /** `value` as an object with no fields but `known`. */
  fields(value: unknown, at: string, known: readonly string[]): Fields {
    if (value === undefined) return {};
    if (!isFields(value)) {
      this.wrong(`${at} is not an object`);
      return {};
    }
    const names = ObjectKeys(value);
    for (let i = 0; i < names.length; i++) {
      const name = names[i]!;
      if (ArrayPrototypeIncludes(known, name)) continue;
      this.wrong(at === 'the default export' && ArrayPrototypeIncludes(LATER, name)
        ? `${name}: Vela does not have this part of build files yet`
        : `${at} has no field ${name}: there are ${listed(known)}`);
    }
    return value;
  }

  text(value: unknown, at: string): string {
    if (typeof value === 'string' && value !== '') return value;
    this.wrong(`${at} is not a text`);
    return '';
  }

  texts(value: unknown, at: string): readonly string[] {
    if (value === undefined) return [];
    if (isTexts(value)) return value;
    this.wrong(`${at} is not a list of texts`);
    return [];
  }

  /** The value `text` of the command line gives the option `name`, `undefined` if it cannot. */
  given(name: string, option: Option, text: string | undefined): boolean | number | string | undefined {
    if (typeof option === 'boolean') {
      if (text === undefined || text === 'true') return true;
      if (text === 'false') return false;
      this.wrong(`--set ${name}=${text}: it is true or false`);
      return undefined;
    }
    if (text === undefined) {
      this.wrong(`--set ${name}: give it a value, ${name}=...`);
      return undefined;
    }
    if (typeof option === 'number') {
      const number = Number(text);
      if (StringPrototypeTrim(text) !== '' && NumberIsFinite(number)) return number;
      this.wrong(`--set ${name}=${text}: it is a number`);
      return undefined;
    }
    if (typeof option !== 'string' && !ArrayPrototypeIncludes(option, text)) {
      this.wrong(`--set ${name}=${text}: it is one of ${listed(option)}`);
      return undefined;
    }
    return text;
  }

  /** The options' values and the text of `#options`. */
  options(value: unknown, set: readonly string[]): { values: Record<string, boolean | number | string>; text: string | null } {
    const values: Record<string, boolean | number | string> = ObjectCreate(null);
    const options: Record<string, Option> = ObjectCreate(null);
    if (value !== undefined && !isFields(value)) this.wrong('options is not an object');
    const entries = isFields(value) ? ObjectEntries(value) : [];
    for (let i = 0; i < entries.length; i++) {
      const name = entries[i]![0];
      const option = entries[i]![1];
      if (RegExpPrototypeExec(NAME, name) === null || RegExpPrototypeExec(TAKEN, name) !== null) {
        this.wrong(`options.${name}: an option cannot have this name`);
      } else if (typeof option === 'boolean' || typeof option === 'string' || (typeof option === 'number' && NumberIsFinite(option))) {
        options[name] = option;
        values[name] = option;
      } else if (isTexts(option) && option.length > 0) {
        options[name] = option as [string, ...string[]];
        values[name] = option[0]!;
      } else {
        this.wrong(`options.${name} is not true, false, a number, a text or a list of texts`);
      }
    }
    const names = ObjectKeys(options);
    for (let i = 0; i < set.length; i++) {
      const equals = StringPrototypeIndexOf(set[i]!, '=');
      const name = equals < 0 ? set[i]! : StringPrototypeSlice(set[i]!, 0, equals);
      const option = options[name];
      if (option === undefined) {
        this.wrong(`--set ${name}: ${names.length === 0 ? 'the build file has no options' : `the options are ${listed(names)}`}`);
        continue;
      }
      const given = this.given(name, option, equals < 0 ? undefined : StringPrototypeSlice(set[i]!, equals + 1));
      if (given !== undefined) values[name] = given;
    }
    if (names.length === 0) return { values, text: null };
    const lines = ArrayPrototypeMap(names, (name: string) => {
      const option = options[name]!;
      const type = typeof option === 'object'
        ? ArrayPrototypeJoin(ArrayPrototypeMap(option, (text: string) => JSONStringify(text)), ' | ')
        : typeof option;
      return `export const ${name}: ${type} = ${JSONStringify(values[name])};\n`;
    });
    return { values, text: `// Made by \`vela build\` from the options in build.ts.\n${ArrayPrototypeJoin(lines, '')}` };
  }

  entries(value: unknown, at: string): [string, unknown][] {
    if (value === undefined) return [];
    if (isFields(value)) return ObjectEntries(value);
    this.wrong(`${at} is not an object`);
    return [];
  }

  steps(value: unknown): Task[] {
    const steps: Task[] = [];
    const entries = this.entries(value, 'steps');
    for (let i = 0; i < entries.length; i++) {
      const name = entries[i]![0];
      const at = `steps.${name}`;
      const fields = this.fields(entries[i]![1] ?? null, at, ['run', 'inputs', 'outputs', 'env', 'needs']);
      let run: PlannedStep['run'] = [];
      if (typeof fields.run === 'function') run = fields.run as (given: StepGiven) => unknown;
      else if (isTexts(fields.run) && fields.run.length > 0 && fields.run[0] !== '') run = fields.run;
      else this.wrong(`${at}.run is not a command, as a list of texts, or a function`);
      const step: Task = {
        kind: 'step',
        name,
        run,
        inputs: this.texts(fields.inputs, `${at}.inputs`),
        outputs: this.texts(fields.outputs, `${at}.outputs`),
        env: this.texts(fields.env, `${at}.env`),
        needs: this.texts(fields.needs, `${at}.needs`),
        after: [],
      };
      const written = ArrayPrototypeMap(step.outputs, clean);
      for (let j = 0; j < steps.length; j++) {
        const other = steps[j] as PlannedStep;
        for (let k = 0; k < other.outputs.length; k++) {
          if (ArrayPrototypeIncludes(written, clean(other.outputs[k]!))) {
            this.wrong(`${at} and steps.${other.name} have the same output, ${other.outputs[k]}`);
          }
        }
      }
      ArrayPrototypePush(steps, step);
    }
    return steps;
  }

  executables(value: unknown, native: boolean, whole: boolean): Task[] {
    const executables: Task[] = [];
    const entries = this.entries(value, 'executables');
    for (let i = 0; i < entries.length; i++) {
      const name = entries[i]![0];
      const at = `executables.${name}`;
      const known = ['main', 'output', 'include', 'conditions', 'nodeOptions', 'needs'];
      const fields = this.fields(entries[i]![1] ?? null, at, known);
      const executable: Task = {
        kind: 'executable',
        name,
        main: this.text(fields.main, `${at}.main`),
        output: fields.output === undefined ? `dist/${name}` : this.text(fields.output, `${at}.output`),
        include: this.texts(fields.include, `${at}.include`),
        conditions: this.texts(fields.conditions, `${at}.conditions`),
        nodeOptions: fields.nodeOptions === undefined ? null : this.text(fields.nodeOptions, `${at}.nodeOptions`),
        native,
        whole,
        needs: this.texts(fields.needs, `${at}.needs`),
        after: [],
      };
      for (let j = 0; j < executables.length; j++) {
        const other = executables[j] as PlannedExecutable;
        if (clean(other.output) === clean(executable.output)) {
          this.wrong(`${at} and executables.${other.name} have the same output, ${executable.output}`);
        }
      }
      ArrayPrototypePush(executables, executable);
    }
    return executables;
  }

  generate(value: unknown, options: boolean): (readonly [string, Generator])[] {
    const modules: (readonly [string, Generator])[] = [];
    const entries = this.entries(value, 'generate');
    for (let i = 0; i < entries.length; i++) {
      const name = entries[i]![0];
      const made: unknown = entries[i]![1];
      const at = `generate['${name}']`;
      if (RegExpPrototypeExec(MODULE, name) === null) this.wrong(`${at}: the name of a module to generate is # and letters, digits, - or _`);
      else if (name === '#options' && options) this.wrong(`${at}: #options is made of the options`);
      else if (typeof made !== 'function') this.wrong(`${at} is not a function`);
      else ArrayPrototypePush(modules, [name, made as Generator] as const);
    }
    return modules;
  }

  /** How C is compiled, in `optimize` or a library's own. */
  compiling(fields: Fields, at: string): void {
    if (fields.level !== undefined && !(typeof fields.level === 'string' && ArrayPrototypeIncludes(LEVELS, fields.level))) {
      this.wrong(`${at}.level is one of ${listed(LEVELS)}`);
    }
    if (fields.lto !== undefined && typeof fields.lto !== 'boolean') this.wrong(`${at}.lto is not true or false`);
    if (fields.strip !== undefined && typeof fields.strip !== 'boolean') this.wrong(`${at}.strip is not true or false`);
  }

  /** One part of a C library: the files that go into it. */
  library(fields: Fields, at: string): string[] {
    const link = this.fields(fields.link, `${at}.link`, LINK);
    for (let i = 0; i < LINK.length; i++) {
      const name = LINK[i]!;
      if (name === 'script' || name === 'frameworks') continue;
      this.texts(link[name], `${at}.link.${name}`);
    }
    if (link.script !== undefined) this.text(link.script, `${at}.link.script`);
    this.texts(fields.flags, `${at}.flags`);
    this.compiling(fields, at);
    const reads = [...this.texts(fields.sources, `${at}.sources`), ...isTexts(link.objects) ? link.objects : []];
    if (fields.header !== undefined) ArrayPrototypePush(reads, this.text(fields.header, `${at}.header`));
    return reads;
  }

  natives(value: unknown, optimize: PlannedNative['optimize'], os: string, generated: readonly (readonly [string, Generator])[]): Task[] {
    const natives: Task[] = [];
    const entries = this.entries(value, 'native');
    if (entries.length === 0) return natives;
    const manifest: unknown = JSONParse(readFileSync('package.json', 'utf8') as string);
    const imports = isFields(manifest) && isFields(manifest.imports) ? manifest.imports : {};
    for (let i = 0; i < entries.length; i++) {
      const name = entries[i]![0];
      const at = `native['${name}']`;
      if (RegExpPrototypeExec(MODULE, name) === null) {
        this.wrong(`${at}: the name of a C library is # and letters, digits, - or _`);
        continue;
      }
      if (name === '#options' || ArrayPrototypeSome(generated, (module: readonly [string, Generator]) => module[0] === name)) {
        this.wrong(`${at}: ${name} is the name of a generated module`);
      }
      const module = this.fields(entries[i]![1] ?? null, at, [...NATIVE, 'needs', 'macos', 'linux']);
      const reads = this.library(module, at);
      const systems = ['macos', 'linux'];
      const here = os === 'darwin' ? 'macos' : os;
      for (let j = 0; j < systems.length; j++) {
        const system = systems[j]!;
        const own = this.library(this.fields(module[system], `${at}.${system}`, NATIVE), `${at}.${system}`);
        if (system === here) ArrayPrototypePush(reads, ...own);
      }
      const needs = this.texts(module.needs, `${at}.needs`);
      const made = `./.vela/gen/${StringPrototypeSlice(name, 1)}.js`;
      const mapped = imports[name];
      const types = isFields(mapped) ? mapped.types : undefined;
      if (!isFields(mapped) || typeof types !== 'string' || mapped.default !== made) {
        this.wrong(`${at}: package.json has to say where it is, "imports": { "${name}": { "types": "./its-functions.d.ts", "default": "${made}" } }`);
        continue;
      }
      ArrayPrototypePush(natives, { kind: 'native', name, types, module, optimize, reads: [...reads, types], needs, after: [] });
    }
    return natives;
  }

  /** Fills in what each task waits for. */
  order(tasks: readonly Task[]): void {
    const named = new SafeMap<string, Task>();
    for (let i = 0; i < tasks.length; i++) {
      const task = tasks[i]!;
      if (named.has(task.name)) this.wrong(`${task.name} is the name of two parts`);
      named.set(task.name, task);
    }
    for (let i = 0; i < tasks.length; i++) {
      const task = tasks[i]!;
      const reads = readBy(task);
      for (let j = 0; j < task.needs.length; j++) {
        const needed = named.get(task.needs[j]!);
        if (needed === undefined) this.wrong(`${at(task)}.needs: there is no step, executable or C library ${task.needs[j]}`);
        else ArrayPrototypePush(task.after, needed);
      }
      for (let j = 0; j < tasks.length; j++) {
        const other = tasks[j]!;
        if (other === task) continue;
        // One executable waits for another only if it names its file: a folder would make both wait.
        const waits = other.kind === 'step' ? overlaps(other.outputs, reads)
          // Which of them a program calls is known when it is built.
          : other.kind === 'native' ? task.kind === 'executable' || overlaps([made(other)], reads)
          : task.kind !== 'executable' ? overlaps([other.output], reads)
            : ArrayPrototypeSome(reads, (path: string) => clean(path) === clean(other.output));
        if (waits) ArrayPrototypePush(task.after, other);
      }
    }
    this.circles(tasks);
  }

  /** Says each set of tasks that wait for one another (Tarjan's strongly connected components). */
  circles(tasks: readonly Task[]): void {
    const index = new SafeMap<Task, number>();
    const low = new SafeMap<Task, number>();
    const stack: Task[] = [];
    const open = new SafeSet<Task>();
    let count = 0;
    const visit = (task: Task): void => {
      index.set(task, count);
      low.set(task, count);
      count++;
      ArrayPrototypePush(stack, task);
      open.add(task);
      for (let i = 0; i < task.after.length; i++) {
        const next = task.after[i]!;
        if (!index.has(next)) {
          visit(next);
          if (low.get(next)! < low.get(task)!) low.set(task, low.get(next)!);
        } else if (open.has(next) && index.get(next)! < low.get(task)!) {
          low.set(task, index.get(next)!);
        }
      }
      if (low.get(task) !== index.get(task)) return;
      const circle: Task[] = [];
      let last: Task;
      do {
        last = stack[stack.length - 1]!;
        stack.length--;
        open.delete(last);
        ArrayPrototypePush(circle, last);
      } while (last !== task);
      if (circle.length > 1) {
        const members = ArrayPrototypeFilter(tasks, (member: Task) => ArrayPrototypeIncludes(circle, member));
        this.wrong(`${listed(ArrayPrototypeMap(members, at))} wait for one another in a circle`);
      } else if (ArrayPrototypeIncludes(task.after, task)) {
        this.wrong(`${at(task)} waits for itself`);
      }
    };
    for (let i = 0; i < tasks.length; i++) {
      if (!index.has(tasks[i]!)) visit(tasks[i]!);
    }
  }

  /** The tasks that are asked for and those they wait for, in the order to do them. */
  asked(tasks: readonly Task[], asked: Asked): Task[] {
    const named = (kind: Task['kind'], names: readonly string[]): Task[] => {
      const all = ArrayPrototypeFilter(tasks, (task: Task) => task.kind === kind);
      const known = ArrayPrototypeMap(all, (task: Task) => task.name);
      for (let i = 0; i < names.length; i++) {
        if (ArrayPrototypeIncludes(known, names[i]!)) continue;
        const what = kind === 'step' ? 'step' : 'executable';
        this.wrong(`there is no ${what} ${names[i]}: ${known.length === 0 ? `there are no ${what}s` : `there are ${listed(known)}`}`);
      }
      return ArrayPrototypeFilter(all, (task: Task) => ArrayPrototypeIncludes(names, task.name));
    };
    const all = asked.names.length === 0 && asked.steps.length === 0;
    const roots = all ? tasks : [...named('step', asked.steps), ...named('executable', asked.names)];
    if (this.problems.length > 0) return [];

    const needing = new SafeMap<Task, boolean>();
    const needsExecutable = (task: Task): boolean => {
      let needs = needing.get(task);
      if (needs === undefined) {
        needs = ArrayPrototypeSome(task.after, (other: Task) => other.kind === 'executable' || needsExecutable(other));
        needing.set(task, needs);
      }
      return needs;
    };
    const done = new SafeSet<Task>();
    const order: Task[] = [];
    const add = (task: Task): void => {
      if (done.has(task)) return;
      done.add(task);
      for (let i = 0; i < task.after.length; i++) add(task.after[i]!);
      ArrayPrototypePush(order, task);
    };
    // Steps that need no executable are first, so that the modules are generated after them.
    for (let pass = 0; pass < 2; pass++) {
      for (let i = 0; i < roots.length; i++) {
        const root = roots[i]!;
        if (pass === 0 && (root.kind === 'executable' || needsExecutable(root))) continue;
        add(root);
      }
    }
    if (!asked.prepare) return order;
    for (let i = 0; i < asked.steps.length; i++) {
      for (let j = 0; j < order.length; j++) {
        if (order[j]!.name === asked.steps[i] && needsExecutable(order[j]!)) {
          this.wrong(`--step ${asked.steps[i]} needs an executable, which --prepare does not build`);
        }
      }
    }
    return ArrayPrototypeFilter(order, (task: Task) => task.kind !== 'executable' && !needsExecutable(task));
  }
}

const at = (task: Task): string => task.kind === 'native' ? `native['${task.name}']` : `${task.kind}s.${task.name}`;
/** The module of a C library. */
const made = (library: PlannedNative): string => `.vela/gen/${StringPrototypeSlice(library.name, 1)}.js`;
const readBy = (task: Task): readonly string[] =>
  task.kind === 'step' ? task.inputs : task.kind === 'native' ? task.reads : [task.main, ...task.include];

/** What `build`, a build file's default export, comes to: `vela build` asks this. */
export async function plan(build: unknown, asked: Asked): Promise<Plan> {
  const reader = new Reader();
  const given: Given = { mode: asked.release ? 'release' : 'dev', target: asked.target };
  const none = (): Plan => ({ problems: reader.problems, options: null, values: {}, generate: [], tasks: [], generateAt: 0, given });
  if (!isFields(build)) {
    reader.wrong('it has no default export made with defineBuild');
    return none();
  }
  const file = reader.fields(build, 'the default export', ['options', 'build', ...PARTS]);
  const options = reader.options(file.options, asked.set);
  const parts: Fields = {};
  for (let i = 0; i < PARTS.length; i++) parts[PARTS[i]!] = file[PARTS[i]!];
  if (typeof file.build === 'function') {
    // Not with values that are not the options'.
    if (reader.problems.length > 0) return none();
    const made: unknown = await file.build({ ...options.values, ...given });
    const returned = reader.fields(made ?? null, 'what build returns', PARTS);
    for (let i = 0; i < PARTS.length; i++) {
      const name = PARTS[i]!;
      if (returned[name] === undefined) continue;
      if (parts[name] !== undefined) reader.wrong(`${name} is there twice: beside build and in what it returns`);
      parts[name] = returned[name];
    }
  } else if (file.build !== undefined) {
    reader.wrong('build is not a function');
  }
  const optimize = reader.fields(parts.optimize, 'optimize', ['native', 'level', 'lto', 'strip', 'link']);
  if (optimize.link !== undefined && optimize.link !== 'whole' && optimize.link !== 'separate') reader.wrong('optimize.link is one of whole, separate');
  if (optimize.native !== undefined && typeof optimize.native !== 'boolean') reader.wrong('optimize.native is not true or false');
  const steps = reader.steps(parts.steps);
  const executables = reader.executables(parts.executables, optimize.native === undefined ? asked.release : optimize.native === true, optimize.link === 'whole');
  const generate = reader.generate(parts.generate, options.text !== null);
  reader.compiling(optimize, 'optimize');
  const compiling = { level: optimize.level ?? (asked.release ? 'speed' : 'none'), lto: optimize.lto, strip: optimize.strip };
  const natives = reader.natives(parts.native, compiling, asked.target.os, generate);
  const all = [...steps, ...natives, ...executables];
  if (all.length === 0 && generate.length === 0 && !asked.prepare && reader.problems.length === 0) reader.wrong('it names no executables');
  reader.order(all);
  if (reader.problems.length > 0) return none();
  const tasks = reader.asked(all, asked);
  if (reader.problems.length > 0) return none();
  // Before the first executable, and before a step that reads what is generated.
  const modules = ArrayPrototypeMap(generate, (module: readonly [string, Generator]) => `.vela/gen/${StringPrototypeSlice(module[0], 1)}.ts`);
  let generateAt = 0;
  while (generateAt < tasks.length) {
    const task = tasks[generateAt]!;
    if (task.kind === 'executable' || overlaps(modules, readBy(task))) break;
    generateAt++;
  }
  return { problems: reader.problems, options: options.text, values: options.values, generate, tasks, generateAt, given };
}

const exported = { defineBuild, plan };
export { exported as 'module.exports' };
export default exported;
