// `vela:build`: what a package's build.ts says of how it is built, and `vela build` reads.
// `vela:build_run` does what it says.

import { readFileSync } from 'node:fs';
import { basename, dirname, matchesGlob, relative, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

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
  SafeWeakSet,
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
  /**
   * What it writes, which makes it a part of the build. A step without any is a command: it runs each time it
   * is asked for, as `vela build name`, or needed.
   */
  readonly outputs?: readonly string[];
  /** Variables it sees besides PATH, HOME and TMPDIR. */
  readonly env?: readonly string[];
  /** What it waits for that the files do not show, and `package#step` of a direct dependency. */
  readonly needs?: readonly (NoInfer<N> | `${string}#${string}`)[];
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
  /**
   * With `optimize.runtime` of `none`: a program of `main`'s functions and these files of C and assembly, as
   * `boot/*.S`, where it starts. A name can have `*`.
   */
  readonly sources?: readonly string[];
  /** The symbol it starts at, when that is not C's `main`. */
  readonly entry?: string;
  /** What it is for, as the C compiler names it, when that is not this system: `aarch64-none-elf`. */
  readonly target?: string;
  /** For the C compiler. */
  readonly flags?: readonly string[];
  /** The linker script, and more for the linker. */
  readonly link?: { readonly script?: string; readonly args?: readonly string[] };
  /** What it waits for that the files do not show, and `package#step` of a direct dependency. */
  readonly needs?: readonly (NoInfer<N> | `${string}#${string}`)[];
}

/** How C is compiled: `-O0`, `-O3` or `-Os`. */
export type Level = 'none' | 'speed' | 'size';

export interface Optimize {
  /**
   * `none`: the package's library and executables have no runtime in them, and are a strict part of TypeScript.
   * Packages that import the library call its machine code when they are built, and C can too. An executable starts
   * at the `main` that its main file exports, or as `sources` say. `linked` if not said.
   */
  readonly runtime?: 'linked' | 'none';
  /** `whole` links the runtime, the machine code and the C into one executable. `separate` if not said. */
  readonly link?: 'whole' | 'separate';
  /**
   * Make machine code when building: in release unless said otherwise. With `only`, a program that
   * is not all machine code is not built. The interpreter is still in the executable.
   */
  readonly native?: boolean | 'only';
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
  /** `.c`, `.m`, `.S` and `.s` files; a file's name can have `*`. */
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
  readonly needs?: readonly (NoInfer<N> | `${string}#${string}`)[];
  readonly macos?: NativePart;
  readonly linux?: NativePart;
}

/** A package as a library without a runtime: what its main file exports, as machine code (docs/bare.md). */
export interface Library {
  /** The file that `exports` in package.json names, unless given. */
  readonly main?: string;
  /** For C, each with a header beside it: `.a`, `.so`, `.dylib`, `.o` or `.c`. `dist/lib<name>.a` unless given. */
  readonly output?: string | readonly string[];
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
  /** With `optimize.runtime` of `none`. */
  readonly library?: Library;
  readonly optimize?: Optimize;
}

export interface Build<O extends Options = Options, S extends string = string, E extends string = string> extends Parts<S, E> {
  /** Other build files that are parts of this one, by their paths from it. What is said here wins. */
  readonly extends?: readonly string[];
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

/** What the root of a workspace says for all of its packages. */
export interface Workspace {
  /** By name, over a package's own default; `--set` wins over these. */
  readonly options?: Readonly<Record<string, boolean | number | string>>;
  /** What a package's `optimize` does not say. */
  readonly defaults?: Optimize;
}

const workspaces = new SafeWeakSet<object>();

/** The default export of the build file of a workspace's root, or its export `workspace`. */
export function defineWorkspace(workspace: Workspace): Workspace {
  workspaces.add(workspace);
  return workspace;
}

export const isWorkspace = (value: unknown): boolean =>
  typeof value === 'object' && value !== null && workspaces.has(value);

/** A direct dependency that has a build file, which was done before. */
export interface Dependency {
  readonly name: string;
  /** Its steps, `null` if what is wrong with it leaves them unknown. */
  readonly steps: readonly string[] | null;
  /** The file that says what was asked of it, to ask for a step. */
  readonly request: string;
}

/** What the command line asks for. */
export interface Asked {
  readonly release: boolean;
  /** `name=value`, or the name of an option that is on or off. */
  readonly set: readonly string[];
  /** The executables to make and the steps to run. If there are none: all but the steps that have to be asked for. */
  readonly names: readonly string[];
  /** Options, generated modules and steps, and no executable. */
  readonly prepare: boolean;
  readonly target: Given['target'];
  /** The build file, or the `package.json` of a package without one. */
  readonly file: string;
  /** Only what the packages that depend on this one can use. */
  readonly dependency: boolean;
  /** More than one package was asked for: a name need only be one of theirs. */
  readonly several: boolean;
  /** Another package of this build depends on it. */
  readonly depended: boolean;
  readonly workspace: Workspace;
  readonly dependencies: readonly Dependency[];
}

export interface PlannedStep {
  readonly kind: 'step';
  readonly name: string;
  readonly run: readonly string[] | ((given: StepGiven) => unknown);
  readonly inputs: readonly string[];
  readonly outputs: readonly string[];
  readonly env: readonly string[];
  /** The folder that a function's paths are from: that of the file which says it. */
  readonly from: string;
}

/** A step of a dependency that is waited for. */
export interface PlannedExternal {
  readonly kind: 'external';
  readonly name: string;
  readonly of: Dependency;
  readonly step: string;
}

export interface PlannedExecutable {
  readonly kind: 'executable';
  readonly name: string;
  readonly main: string;
  readonly output: string;
  readonly include: readonly string[];
  readonly conditions: readonly string[];
  readonly nodeOptions: string | null;
  readonly native: boolean | 'only';
  /** `optimize.link` is `whole`. */
  readonly whole: boolean;
  /** One without a runtime, and what it is made of besides `main`. */
  readonly bare: Bare | null;
}

export interface Bare {
  readonly sources: readonly string[];
  readonly entry: string | null;
  readonly target: string | null;
  readonly flags: readonly string[];
  readonly script: string | null;
  readonly args: readonly string[];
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
  /** It is made of the package's own TypeScript: the main file, and what is made for C. */
  readonly library?: { readonly main: string; readonly outputs: readonly string[] };
}

export type Task = (PlannedStep | PlannedExecutable | PlannedNative | PlannedExternal) & {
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
  generate: Module[];
  /** What was asked for by name and is here, and the steps there are. */
  used: string[];
  steps: string[];
  /** What to do, each after what it waits for. */
  tasks: Task[];
  /** The task before which the modules are generated; the number of tasks if after them all. */
  generateAt: number;
  given: Given;
}

/** A module to generate: its name, function, and the folder its paths are from. */
export type Module = readonly [string, Generator, string];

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

const PARTS = ['steps', 'generate', 'native', 'executables', 'library', 'optimize'];
/** The package's own library among its C libraries, which a program does not import by this name. */
const LIBRARY = '#library';
/** The fields of an executable that only one without a runtime has. */
const BARE = ['sources', 'entry', 'target', 'flags', 'link'];
const NATIVE = ['header', 'sources', 'link', 'level', 'lto', 'strip', 'flags'];
export const OPTIMIZE = ['runtime', 'native', 'level', 'lto', 'strip', 'link'];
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
      this.wrong(`${at} has no field ${name}: there are ${listed(known)}`);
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
  options(value: unknown, asked: Asked, used: string[]): { values: Record<string, boolean | number | string>; text: string | null } {
    const { set } = asked;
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
    const shared = this.entries(asked.workspace.options, "the workspace's options");
    for (let i = 0; i < shared.length; i++) {
      const name = shared[i]![0];
      const option = options[name];
      if (option === undefined) continue;
      const value = shared[i]![1] as boolean | number | string;
      const fits = typeof option === 'object'
        ? typeof value === 'string' && ArrayPrototypeIncludes(option, value)
        : typeof value === typeof option;
      if (fits) values[name] = value;
      else {
        const what = typeof option === 'object' ? `one of ${listed(option)}` : `a ${typeof option}`;
        this.wrong(`options.${name}: the workspace gives it ${JSONStringify(value)}, and it is ${what}`);
      }
    }
    for (let i = 0; i < set.length; i++) {
      const equals = StringPrototypeIndexOf(set[i]!, '=');
      const name = equals < 0 ? set[i]! : StringPrototypeSlice(set[i]!, 0, equals);
      const option = options[name];
      if (option !== undefined) ArrayPrototypePush(used, set[i]!);
      else if (asked.several) continue;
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

  steps(value: unknown, from: SafeMap<string, string>): Task[] {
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
        from: from.get(`steps.${name}`) ?? '',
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

  /** What `fields` says of an executable without a runtime, `null` for another. */
  bare(fields: Fields, at: string, runtime: unknown): Bare | null {
    const said = ArrayPrototypeFilter(BARE, (name: string) => fields[name] !== undefined);
    if (runtime !== 'none') {
      if (said.length > 0) this.wrong(`${at}.${said[0]} is for an executable without a runtime, which optimize: { runtime: 'none' } says`);
      return null;
    }
    const others = ['include', 'nodeOptions'];
    for (let i = 0; i < others.length; i++) {
      if (fields[others[i]!] !== undefined) this.wrong(`${at}.${others[i]} is for an executable with a runtime, and optimize.runtime is none`);
    }
    const optional = (value: unknown, name: string): string | null => value === undefined ? null : this.text(value, `${at}.${name}`);
    const link = this.fields(fields.link, `${at}.link`, ['script', 'args']);
    return {
      sources: this.texts(fields.sources, `${at}.sources`),
      entry: optional(fields.entry, 'entry'),
      target: optional(fields.target, 'target'),
      flags: this.texts(fields.flags, `${at}.flags`),
      script: optional(link.script, 'link.script'),
      args: this.texts(link.args, `${at}.link.args`),
    };
  }

  executables(value: unknown, native: boolean | 'only', whole: boolean, runtime: unknown): Task[] {
    const executables: Task[] = [];
    const entries = this.entries(value, 'executables');
    for (let i = 0; i < entries.length; i++) {
      const name = entries[i]![0];
      const at = `executables.${name}`;
      const known = ['main', 'output', 'include', 'conditions', 'nodeOptions', 'needs', ...BARE];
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
        bare: this.bare(fields, at, runtime),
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

  generate(value: unknown, options: boolean, from: SafeMap<string, string>): Module[] {
    const modules: Module[] = [];
    const entries = this.entries(value, 'generate');
    for (let i = 0; i < entries.length; i++) {
      const name = entries[i]![0];
      const made: unknown = entries[i]![1];
      const at = `generate['${name}']`;
      if (RegExpPrototypeExec(MODULE, name) === null) this.wrong(`${at}: the name of a module to generate is # and letters, digits, - or _`);
      else if (name === '#options' && options) this.wrong(`${at}: #options is made of the options`);
      else if (typeof made !== 'function') this.wrong(`${at} is not a function`);
      else ArrayPrototypePush(modules, [name, made as Generator, from.get(`generate.${name}`) ?? ''] as const);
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

  /** The package's own library without a runtime. */
  own(fields: Fields, asked: Asked, alone: boolean): Task | null {
    const manifest: unknown = JSONParse(readFileSync('package.json', 'utf8') as string);
    const { name, exports } = isFields(manifest) ? manifest : {} as Fields;
    let main = fields.main === undefined ? undefined : this.text(fields.main, 'library.main');
    // `"exports": "./src/index.ts"`, or the same under "." and a condition.
    let offered: unknown = exports;
    const keys = ['.', 'default', 'import'];
    for (let i = 0; i < keys.length; i++) {
      if (isFields(offered) && offered[keys[i]!] !== undefined) offered = offered[keys[i]!];
    }
    if (main === undefined && typeof offered === 'string' && RegExpPrototypeExec(SOURCE, offered) !== null) main = offered;
    if (main === undefined) {
      // An executable without a runtime is enough.
      if (!alone) return null;
      this.wrong("optimize.runtime is none, and nothing says the library's main file: library.main, or exports in package.json with TypeScript");
    }
    const plain = typeof name === 'string' ? StringPrototypeSlice(name, StringPrototypeIndexOf(name, '/') + 1) : 'library';
    const { output = `dist/lib${plain}.a` } = fields;
    const outputs = typeof output === 'string' ? [output] : this.texts(output, 'library.output');
    return {
      kind: 'native', name: LIBRARY, types: '', module: {}, optimize: { level: undefined, lto: undefined, strip: undefined },
      reads: [main ?? ''], needs: [], after: [], library: { main: main ?? '', outputs: asked.dependency ? [] : outputs },
    };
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

  natives(value: unknown, optimize: PlannedNative['optimize'], os: string, generated: readonly Module[]): Task[] {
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
      if (name === '#options' || ArrayPrototypeSome(generated, (module: Module) => module[0] === name)) {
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

  /** A task for `package#step`, `undefined` if there is none. */
  external(ref: string, hash: number, asked: Asked, at: string): Task | undefined {
    const name = StringPrototypeSlice(ref, 0, hash);
    const step = StringPrototypeSlice(ref, hash + 1);
    const of = ArrayPrototypeFilter(asked.dependencies, (dependency: Dependency) => dependency.name === name)[0];
    if (of === undefined) {
      this.wrong(`${at}.needs: ${name} is not a direct dependency with a build file, and only the steps of those can be named`);
    } else if (of.steps !== null && !ArrayPrototypeIncludes(of.steps, step)) {
      this.wrong(`${at}.needs: ${name} has no step ${step}`);
    } else {
      return { kind: 'external', name: ref, of, step, needs: [], after: [] };
    }
    return undefined;
  }

  /** Fills in what each task waits for. */
  order(tasks: readonly Task[], asked: Asked): void {
    const external = new SafeMap<string, Task>();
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
        const ref = task.needs[j]!;
        // `#name` is a C library of this package.
        const hash = StringPrototypeIndexOf(ref, '#');
        let needed = named.get(ref);
        if (needed === undefined && hash > 0) {
          needed = external.get(ref) ?? this.external(ref, hash, asked, at(task));
          if (needed !== undefined) external.set(ref, needed);
        } else if (needed === undefined) {
          this.wrong(`${at(task)}.needs: there is no step, executable or C library ${ref}`);
        }
        if (needed !== undefined) ArrayPrototypePush(task.after, needed);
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
  asked(tasks: readonly Task[], asked: Asked, generates: boolean, used: string[]): Task[] {
    const { names } = asked;
    const all = names.length === 0;
    // What writes nothing that it says is not a part of anything.
    const isCommand = (task: Task): boolean => task.kind === 'step' && task.outputs.length === 0;
    const nameable = ArrayPrototypeFilter(tasks, (task: Task) => task.kind === 'step' || task.kind === 'executable');
    const known = ArrayPrototypeMap(nameable, (task: Task) => task.name);
    for (let i = 0; i < names.length; i++) {
      if (ArrayPrototypeIncludes(known, names[i]!)) ArrayPrototypePush(used, names[i]!);
      else if (!asked.several) {
        this.wrong(`there is no step or executable ${names[i]}: ${known.length === 0 ? 'there are none' : `there are ${listed(known)}`}`);
      }
    }
    const named = ArrayPrototypeFilter(nameable, (task: Task) => ArrayPrototypeIncludes(names, task.name));
    let roots = all ? ArrayPrototypeFilter(tasks, (task: Task) => !isCommand(task)) : named;
    if (all && roots.length === 0 && known.length > 0 && !generates && !asked.prepare && !asked.dependency && !asked.several && asked.dependencies.length === 0) {
      this.wrong(`its steps have no outputs, and so run only when they are asked for, as \`vela build ${known[0]}\`: there are ${listed(known)}`);
    }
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
    if (asked.dependency || (!all && asked.depended)) {
      // What the packages that depend on it can use. What a generated module reads cannot be known,
      // so with one every step that writes may be needed.
      const used = ArrayPrototypeFilter(tasks, (task: Task) =>
        task.kind === 'native' || (generates && task.kind === 'step' && !isCommand(task) && !needsExecutable(task)));
      roots = [...used, ...named];
    }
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
    if (!asked.prepare && !asked.dependency) return order;
    for (let i = 0; i < named.length; i++) {
      const task = named[i]!;
      if (task.kind === 'step' && needsExecutable(task)) {
        this.wrong(`${task.name} needs an executable, which --prepare does not build, nor a build for a dependent`);
      }
    }
    return ArrayPrototypeFilter(order, (task: Task) => task.kind !== 'executable' && !needsExecutable(task));
  }
}

const at = (task: Task): string => task.name === LIBRARY ? 'library' : task.kind === 'native' ? `native['${task.name}']` : `${task.kind}s.${task.name}`;
/** The module of a C library. */
const made = (library: PlannedNative): string => `.vela/gen/${StringPrototypeSlice(library.name, 1)}.js`;
const readBy = (task: Task): readonly string[] =>
  task.kind === 'step' ? task.inputs
    : task.kind === 'native' ? task.reads
      : task.kind === 'executable' ? [task.main, ...task.include, ...task.bare?.sources ?? []] : [];

/** A build file, and those it extends. */
interface Source {
  /** From the package's folder, as is `folder`, which is empty for the folder itself. */
  readonly name: string;
  readonly folder: string;
  readonly object: Fields;
  readonly extended: Source[];
}

/** What a name has in the files, and which of them says it. */
interface Entry {
  readonly value: unknown;
  readonly by: Source;
}

const SECTIONS = ['steps', 'generate', 'native', 'executables', 'library', 'optimize'];

const SOURCE = /\.(?:ts|mts|cts|tsx)$/;

/** The programs that the `bin` of a `package.json` names by their TypeScript, each with its main file. One
 * that names JavaScript is made already, by another tool or for npm. */
export function programs(manifest: unknown): Record<string, string> {
  const made: Record<string, string> = ObjectCreate(null);
  if (!isFields(manifest)) return made;
  const { bin, name } = manifest;
  const add = (name: string, main: unknown): void => {
    if (typeof main === 'string' && RegExpPrototypeExec(SOURCE, main) !== null) made[name] = main;
  };
  // As npm names it: the package's name without its scope.
  if (typeof bin === 'string' && typeof name === 'string') add(StringPrototypeSlice(name, StringPrototypeIndexOf(name, '/') + 1), bin);
  const entries = isFields(bin) ? ObjectEntries(bin) : [];
  for (let i = 0; i < entries.length; i++) add(entries[i]![0], entries[i]![1]);
  return made;
}

/** Whether what a package builds is in its `package.json` alone, as `file` is that and no build file. */
export const isManifest = (file: string): boolean => basename(file) === 'package.json';

/** The default export of a build file, which for a `package.json` says nothing more than that does. */
export async function load(file: string): Promise<unknown> {
  return isManifest(file) ? {} : (await import(pathToFileURL(file).href) as { default?: unknown }).default;
}

/** `object` and the files it extends, `undefined` for one that cannot be read. */
async function source(reader: Reader, object: Fields, path: string, above: string[]): Promise<Source> {
  const name = clean(path);
  const folder = above.length === 0 ? '' : clean(dirname(path));
  reader.fields(object, above.length === 0 ? 'the default export' : `the default export of ${name}`,
    ['extends', 'options', 'build', ...PARTS]);
  const extended: Source[] = [];
  const paths = reader.texts(object.extends, 'extends');
  ArrayPrototypePush(above, path);
  for (let i = 0; i < paths.length; i++) {
    const file = resolve(dirname(path), paths[i]!);
    if (ArrayPrototypeIncludes(above, file)) {
      reader.wrong(`${name} extends ${clean(file)}, which extends it`);
      continue;
    }
    let made: unknown;
    try {
      made = (await import(pathToFileURL(file).href) as { default?: unknown }).default;
    } catch (error) {
      reader.wrong(`${name} extends ${paths[i]}, which cannot be loaded: ${(error as Error).message}`);
      continue;
    }
    if (!isFields(made)) reader.wrong(`${clean(file)} has no default export made with defineBuild`);
    else ArrayPrototypePush(extended, await source(reader, made, file, above));
  }
  above.length--;
  return { name, folder, object, extended };
}

/** `path` as written in a file of `folder`, from the package's folder. */
const from = (folder: string, path: unknown): unknown =>
  folder === '' || typeof path !== 'string' || path === '' ? path : clean(resolve(folder, path)) || '.';
const fromAll = (folder: string, paths: unknown): unknown =>
  isTexts(paths) ? ArrayPrototypeMap(paths, (path: string) => from(folder, path)) : paths;

/** `fields` with the paths of `names` counted from the package's folder. */
function rebased(folder: string, fields: Fields, names: readonly string[]): Fields {
  const made: Fields = { ...fields };
  for (let i = 0; i < names.length; i++) {
    const name = names[i]!;
    const value = made[name];
    if (value !== undefined) made[name] = ArrayIsArray(value) ? fromAll(folder, value) : from(folder, value);
  }
  return made;
}

function library(folder: string, fields: Fields): Fields {
  const made = rebased(folder, fields, ['header', 'sources']);
  if (isFields(made.link)) {
    const link = rebased(folder, made.link, ['objects', 'searchPaths', 'script']);
    if (ArrayIsArray(link.frameworks)) {
      link.frameworks = ArrayPrototypeMap(link.frameworks, (framework: unknown) =>
        isFields(framework) ? rebased(folder, framework, ['path']) : framework);
    }
    made.link = link;
  }
  if (isFields(made.macos)) made.macos = library(folder, made.macos);
  if (isFields(made.linux)) made.linux = library(folder, made.linux);
  return made;
}

/** A part as it is read: with paths from the package's folder. */
function placed(section: string, folder: string, value: unknown): unknown {
  if (folder !== '' && section === 'library') return ArrayIsArray(value) ? fromAll(folder, value) : from(folder, value);
  if (folder === '' || !isFields(value)) return value;
  if (section === 'steps') return rebased(folder, value, ['inputs', 'outputs']);
  if (section === 'executables') {
    const made = rebased(folder, value, ['main', 'output', 'include', 'sources']);
    return isFields(made.link) ? { ...made, link: rebased(folder, made.link, ['script']) } : made;
  }
  return section === 'native' ? library(folder, value) : value;
}

/** Adds what the files that `of` extends say, which two of them cannot both, and then what it says. */
function merge(reader: Reader, into: SafeMap<string, Entry>, of: Source, own: (of: Source) => [string, Entry][]): void {
  const theirs = new SafeMap<string, Entry>();
  for (let i = 0; i < of.extended.length; i++) {
    const one = new SafeMap<string, Entry>();
    merge(reader, one, of.extended[i]!, own);
    one.forEach((entry: Entry, key: string) => {
      const other = theirs.get(key);
      if (other !== undefined && other.by.name !== entry.by.name) {
        reader.wrong(`${key} is in both ${other.by.name} and ${entry.by.name}, which ${of.name} extends`);
      }
      theirs.set(key, entry);
    });
  }
  theirs.forEach((entry: Entry, key: string) => into.set(key, entry));
  const entries = own(of);
  for (let i = 0; i < entries.length; i++) into.set(entries[i]![0], entries[i]![1]);
}

/** Adds the programs of the package's `bin` to `executables`, but those it has by name or main file. */
function named(executables: Fields): void {
  const bin = programs(JSONParse(readFileSync('package.json', 'utf8') as string));
  const mains = ArrayPrototypeMap(ObjectKeys(executables), (name: string) => {
    const executable = executables[name];
    return isFields(executable) && typeof executable.main === 'string' ? clean(executable.main) : '';
  });
  const names = ObjectKeys(bin);
  for (let i = 0; i < names.length; i++) {
    const name = names[i]!;
    if (executables[name] === undefined && !ArrayPrototypeIncludes(mains, clean(bin[name]!))) executables[name] = { main: bin[name] };
  }
}

/** What `build`, a build file's default export, comes to: `vela build` asks this. */
export async function plan(build: unknown, asked: Asked): Promise<Plan> {
  const reader = new Reader();
  const given: Given = { mode: asked.release ? 'release' : 'dev', target: asked.target };
  const used: string[] = [];
  const none = (): Plan => ({
    problems: reader.problems, options: null, values: {}, generate: [], used, steps: [], tasks: [], generateAt: 0, given,
  });
  if (!isFields(build)) {
    reader.wrong('it has no default export made with defineBuild');
    return none();
  }
  const root = await source(reader, build, asked.file, []);

  const declared = new SafeMap<string, Entry>();
  merge(reader, declared, root, (of: Source) =>
    ArrayPrototypeMap(reader.entries(of.object.options, 'options'), (entry: [string, unknown]): [string, Entry] =>
      [entry[0], { value: entry[1], by: of }]));
  const merged: Fields = ObjectCreate(null);
  declared.forEach((entry: Entry, name: string) => merged[name] = entry.value);
  const options = reader.options(merged, asked, used);
  // Not with values that are not the options'.
  if (reader.problems.length > 0) return none();

  // What each file says: beside `build`, and what that returns.
  const said = new SafeMap<Source, Fields>();
  const call = async (of: Source): Promise<void> => {
    for (let i = 0; i < of.extended.length; i++) await call(of.extended[i]!);
    const parts: Fields = {};
    for (let i = 0; i < PARTS.length; i++) parts[PARTS[i]!] = of.object[PARTS[i]!];
    const make = of.object.build;
    if (typeof make === 'function') {
      const made: unknown = await (make as (given: unknown) => unknown)({ ...options.values, ...given });
      const returned = reader.fields(made ?? null, 'what build returns', PARTS);
      for (let i = 0; i < PARTS.length; i++) {
        const name = PARTS[i]!;
        if (returned[name] === undefined) continue;
        if (parts[name] !== undefined) reader.wrong(`${name} is there twice: beside build and in what it returns`);
        parts[name] = returned[name];
      }
    } else if (make !== undefined) {
      reader.wrong('build is not a function');
    }
    said.set(of, parts);
  };
  await call(root);

  const sections: Fields = {};
  const folders = new SafeMap<string, string>();
  for (let i = 0; i < SECTIONS.length; i++) {
    const section = SECTIONS[i]!;
    const entries = new SafeMap<string, Entry>();
    merge(reader, entries, root, (of: Source) =>
      ArrayPrototypeMap(reader.entries(said.get(of)![section], section), (entry: [string, unknown]): [string, Entry] =>
        [`${section}.${entry[0]}`, { value: placed(section, of.folder, entry[1]), by: of }]));
    const made: Fields = ObjectCreate(null);
    entries.forEach((entry: Entry, key: string) => {
      made[StringPrototypeSlice(key, section.length + 1)] = entry.value;
      folders.set(key, entry.by.folder);
    });
    sections[section] = made;
  }

  const defaults = reader.fields(asked.workspace.defaults, "the workspace's defaults", OPTIMIZE);
  const optimize: Fields = { ...defaults, ...reader.fields(sections.optimize, 'optimize', OPTIMIZE) };
  if (optimize.link !== undefined && optimize.link !== 'whole' && optimize.link !== 'separate') reader.wrong('optimize.link is one of whole, separate');
  const { native = asked.release } = optimize;
  const makes = native === true || native === 'only' ? native : false;
  if (typeof native !== 'boolean' && native !== 'only') reader.wrong('optimize.native is one of true, false, only');
  const steps = reader.steps(sections.steps, folders);
  named(sections.executables as Fields);
  const { runtime = 'linked' } = reader.fields(sections.optimize, 'optimize', OPTIMIZE);
  const executables = reader.executables(sections.executables, makes, optimize.link === 'whole', runtime);
  const generate = reader.generate(sections.generate, options.text !== null, folders);
  reader.compiling(optimize, 'optimize');
  const compiling = { level: optimize.level ?? (asked.release ? 'speed' : 'none'), lto: optimize.lto, strip: optimize.strip };
  const natives = reader.natives(sections.native, compiling, asked.target.os, generate);
  const library = reader.fields(sections.library, 'library', ['main', 'output']);
  // Each package says it of itself: one without a library would have nothing to be.
  if (defaults.runtime !== undefined) reader.wrong("the workspace's defaults cannot have runtime, which each package says of its own library");
  if (runtime !== 'linked' && runtime !== 'none') reader.wrong('optimize.runtime is one of linked, none');
  if (runtime === 'none') {
    const alone = !ArrayPrototypeSome(executables, (task: Task) => task.kind === 'executable' && task.bare !== null);
    const own = reader.own(library, asked, alone);
    if (own !== null) ArrayPrototypePush(natives, own);
  } else if (ObjectKeys(library).length > 0) reader.wrong("library: one that is made has no runtime, which optimize: { runtime: 'none' } says");
  const all = [...steps, ...natives, ...executables];
  const nothing = all.length === 0 && generate.length === 0;
  if (nothing && !asked.prepare && !asked.dependency && !asked.several && reader.problems.length === 0) {
    reader.wrong('it names no executables, and package.json has no bin of TypeScript');
  }
  reader.order(all, asked);
  if (reader.problems.length > 0) return none();
  const tasks = reader.asked(all, asked, generate.length > 0, used);
  if (reader.problems.length > 0) return none();
  // Before the first executable, and before a step that reads what is generated.
  const modules = ArrayPrototypeMap(generate, (module: Module) => `.vela/gen/${StringPrototypeSlice(module[0], 1)}.ts`);
  let generateAt = 0;
  while (generateAt < tasks.length) {
    const task = tasks[generateAt]!;
    if (task.kind === 'executable' || overlaps(modules, readBy(task))) break;
    generateAt++;
  }
  return {
    problems: reader.problems, options: options.text, values: options.values, generate, used,
    steps: ArrayPrototypeMap(steps, (step: Task) => step.name), tasks, generateAt, given,
  };
}

const exported = { defineBuild, defineWorkspace, isManifest, isWorkspace, load, plan, programs };
export { exported as 'module.exports' };
export default exported;
