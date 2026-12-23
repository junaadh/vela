// Runs before every program: `console`, whose lines are effects.
import { emit } from "vela:host";

const {
  ArrayIsArray, ArrayPrototypeIncludes, ArrayPrototypeJoin, ArrayPrototypePush, BigIntPrototypeToString,
  ErrorPrototype, JSONStringify, MapPrototype, MapPrototypeForEach, NumberPrototypeToString, ObjectIs,
  ObjectPrototypeHasOwnProperty, ObjectPrototypeIsPrototypeOf, ReflectGetOwnPropertyDescriptor, ReflectGetPrototypeOf,
  ReflectOwnKeys, RegExpPrototypeExec, SetPrototype, SetPrototypeForEach, StringPrototypeRepeat, StringPrototypeSlice,
  SymbolPrototypeToString,
} = primordials;

const WIDTH = 72;
const DEPTH = 2;
const MOST = 100;

function quoted(text: string): string {
  const json = JSONStringify(text);
  if (RegExpPrototypeExec(/'/, text) !== null) {
    return json;
  }
  let out = "";
  const inner = StringPrototypeSlice(json, 1, -1);
  for (let i = 0; i < inner.length; i++) {
    if (inner[i] === "\\" && inner[i + 1] === '"') {
      continue;
    }
    out += inner[i];
  }
  return `'${out}'`;
}

function className(value: object): string | null {
  for (let at: object | null = value; at !== null; at = ReflectGetPrototypeOf(at)) {
    const made = ReflectGetOwnPropertyDescriptor(at, "constructor")?.value as unknown;
    if (typeof made === "function" && typeof made.name === "string" && made.name !== "") {
      return made.name;
    }
  }
  return null;
}

function keyText(key: string | symbol): string {
  if (typeof key === "symbol") {
    return `[${SymbolPrototypeToString(key)}]`;
  }
  return RegExpPrototypeExec(/^[a-zA-Z_$][a-zA-Z_$0-9]*$/, key) !== null ? key : quoted(key);
}

function listed(open: string, items: string[], close: string, depth: number): string {
  if (items.length === 0) {
    return open + close;
  }
  const line = ArrayPrototypeJoin(items, ", ");
  if (line.length + open.length + depth * 2 <= WIDTH && RegExpPrototypeExec(/\n/, line) === null) {
    return `${open} ${line} ${close}`;
  }
  const indent = StringPrototypeRepeat("  ", depth);
  return `${open}\n${indent}  ${ArrayPrototypeJoin(items, `,\n${indent}  `)}\n${indent}${close}`;
}

function inspect(value: unknown, depth: number, seen: unknown[]): string {
  switch (typeof value) {
    case "string":
      return quoted(value);
    case "number":
      return ObjectIs(value, -0) ? "-0" : NumberPrototypeToString(value);
    case "bigint":
      return `${BigIntPrototypeToString(value)}n`;
    case "symbol":
      return SymbolPrototypeToString(value);
    case "undefined":
    case "boolean":
      return `${value}`;
  }
  if (value === null) {
    return "null";
  }
  const object = value as object;
  if (ArrayPrototypeIncludes(seen, object)) {
    return "[Circular *1]";
  }
  const name = className(object);
  const shown = name ?? "[Object: null prototype]";
  const array = ArrayIsArray(object);
  let open = name === "Object" ? "{" : `${shown} {`;
  const items: string[] = [];
  const inner = [...seen, object];
  if (typeof object === "function") {
    const own = (object as { name?: unknown }).name;
    const text = typeof own === "string" && own !== "" ? `[Function: ${own}]` : "[Function (anonymous)]";
    return text;
  }
  if (ObjectPrototypeIsPrototypeOf(ErrorPrototype, object)) {
    const stack = (object as Error).stack;
    return typeof stack === "string" && stack !== "" ? stack : `[${shown}: ${(object as Error).message}]`;
  }
  if (depth > DEPTH) {
    return array ? "[Array]" : `[${shown}]`;
  }
  const isMap = ObjectPrototypeIsPrototypeOf(MapPrototype, object);
  const isSet = ObjectPrototypeIsPrototypeOf(SetPrototype, object);
  if (isMap) {
    open = `${shown}(${(object as Map<unknown, unknown>).size}) {`;
    MapPrototypeForEach(object as Map<unknown, unknown>, (item: unknown, key: unknown) => {
      ArrayPrototypePush(items, `${inspect(key, depth + 1, inner)} => ${inspect(item, depth + 1, inner)}`);
    });
  } else if (isSet) {
    open = `${shown}(${(object as Set<unknown>).size}) {`;
    SetPrototypeForEach(object as Set<unknown>, (item: unknown) => {
      ArrayPrototypePush(items, inspect(item, depth + 1, inner));
    });
  } else if (array) {
    const list = object as unknown[];
    open = name === "Array" ? "[" : `${shown}(${list.length}) [`;
    let holes = 0;
    const flush = (): void => {
      if (holes > 0) {
        ArrayPrototypePush(items, `<${holes} empty item${holes === 1 ? "" : "s"}>`);
        holes = 0;
      }
    };
    let i = 0;
    for (; i < list.length && items.length < MOST; i++) {
      if (ObjectPrototypeHasOwnProperty(list, i)) {
        flush();
        ArrayPrototypePush(items, inspect(list[i], depth + 1, inner));
      } else {
        holes++;
      }
    }
    flush();
    if (i < list.length) {
      const left = list.length - i;
      ArrayPrototypePush(items, `... ${left} more item${left === 1 ? "" : "s"}`);
    }
  }
  const keys = ReflectOwnKeys(object);
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    if (array && typeof key === "string" && RegExpPrototypeExec(/^(?:[0-9]+|length)$/, key) !== null) {
      continue;
    }
    const property = ReflectGetOwnPropertyDescriptor(object, key);
    if (property === undefined || !property.enumerable) {
      continue;
    }
    const accessor = property.get !== undefined ? (property.set !== undefined ? "[Getter/Setter]" : "[Getter]") : property.set !== undefined ? "[Setter]" : null;
    ArrayPrototypePush(items, `${keyText(key)}: ${accessor ?? inspect(property.value, depth + 1, inner)}`);
  }
  return listed(open, items, array ? "]" : "}", depth);
}

function line(args: unknown[]): string {
  let out = "";
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    out += (i > 0 ? " " : "") + (typeof arg === "string" ? arg : inspect(arg, 0, []));
  }
  return out;
}

const writer = (name: string): ((...args: unknown[]) => void) =>
  ({ [name](...args: unknown[]): void { emit(`console.${name}`, line(args)); } })[name];

Object.defineProperty(globalThis, "console", {
  value: { log: writer("log"), info: writer("info"), warn: writer("warn"), error: writer("error"), debug: writer("debug") },
  writable: true,
  enumerable: false,
  configurable: true,
});
