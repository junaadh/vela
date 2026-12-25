// `JSON`: `parse` (with revivers, and the `context` that gives a primitive's source
// text), `stringify` (`toJSON`, replacers, indentation) and `rawJSON`. The VM reads JSON
// text and quotes strings (vela-vm src/heap/json.rs); the rest is the specification's.
// Part of the prelude: see `builtins` in vela-front/src/lib.rs for the order.

// [[IsRawJSON]].
const isRawJSONSlot: unique symbol = __vela_native("newPrivateSymbol", "IsRawJSON");

type Reviver = (this: unknown, key: string, value: unknown, context: unknown) => unknown;
type Replacer = (this: unknown, key: string, value: unknown) => unknown;

// What `stringify` keeps while it works: the objects it is inside (to find cycles),
// the indentation, the replacer and the property list.
interface JsonState {
  // The objects being written, and the property that led to each.
  stack: unknown[];
  path: string[];
  indent: string;
  gap: string;
  // Whether members get lines of their own.
  lines: boolean;
  replacer: Replacer | undefined;
  keys: string[] | undefined;
}

// InternalizeJSONProperty, with `record` the parse's record of the value first read at
// `holder[name]` (see `json_value` in heap/json.rs).
function internalize(holder: Properties, name: string, reviver: Reviver, record: unknown): unknown {
  const val = holder[name];
  const context = __vela_native("createObject", Object.prototype) as Properties;
  if (isObject(val)) {
    const target = val as Properties;
    if (__vela_native("isArray", val)) {
      const records = __vela_native("isArray", record) ? (record as unknown[]) : undefined;
      const len = toLength(target.length);
      for (let i = 0; i < len; i++) {
        const key = "" + i;
        const element = internalize(target, key, reviver, records === undefined ? undefined : records[i]);
        if (element === undefined) {
          try { delete target[key]; } catch (e) { if (!(e instanceof TypeError)) throw e; }
        } else {
          try { __vela_native("defineProperty", target, key, element, 7); } catch (e) { if (!(e instanceof TypeError)) throw e; }
        }
      }
    } else {
      const records = isObject(record) && !__vela_native("isArray", record) ? (record as Properties) : undefined;
      for (const key of enumerableKeys(target)) {
        const element = internalize(target, key, reviver, records === undefined ? undefined : records[key]);
        if (element === undefined) {
          try { delete target[key]; } catch (e) { if (!(e instanceof TypeError)) throw e; }
        } else {
          try { __vela_native("defineProperty", target, key, element, 7); } catch (e) { if (!(e instanceof TypeError)) throw e; }
        }
      }
    }
  } else if (__vela_native("isArray", record) && sameValue((record as unknown[])[1], val)) {
    context.source = (record as unknown[])[0];
  }
  // The `context` argument is Node 21's.
  if (__vela_node_version < 210000) {
    return __vela_call(reviver, holder, name, val);
  }
  return __vela_call(reviver, holder, name, val, context);
}

// Calls `value.toJSON(key)` when `value` is an object or BigInt with a callable `toJSON`.
function applyToJSON(value: unknown, key: string): unknown {
  if (isObject(value) || typeof value === "bigint") {
    const toJSON = (value as Properties).toJSON;
    if (typeof toJSON === "function") {
      return __vela_call(toJSON, value, key);
    }
  }
  return value;
}

// JSON text for a primitive (or function, which gives `undefined`).
function serializePrimitive(value: unknown): string | undefined {
  if (value === null) {
    return "null";
  }
  if (value === true) {
    return "true";
  }
  if (value === false) {
    return "false";
  }
  if (typeof value === "string") {
    return __vela_native("jsonQuote", value);
  }
  if (typeof value === "number") {
    return value === value && value !== Infinity && value !== -Infinity ? "" + value : "null";
  }
  if (typeof value === "bigint") {
    throw new TypeError("Do not know how to serialize a BigInt");
  }
  return undefined;
}

// SerializeJSONProperty after `toJSON` and `replacer`.
function serializeValue(state: JsonState, key: string, value: unknown): string | undefined {
  // Wrappers: `new Number(1)` is 1, `new String("a")` is "a".
  const boxed = primitiveOf(value);
  if (typeof boxed === "number") {
    value = toNumber(value);
  } else if (typeof boxed === "string") {
    value = stringOf(value);
  } else if (typeof boxed === "boolean" || typeof boxed === "bigint") {
    value = boxed;
  }
  if (isObject(value) && typeof value !== "function") {
    if ((value as Properties)[isRawJSONSlot] === true) {
      return (value as Properties).rawJSON as string;
    }
    return __vela_native("isArray", value)
      ? serializeArray(state, value as unknown[], key)
      : serializeObject(state, value as Properties, key);
  }
  return serializePrimitive(value);
}

// SerializeJSONProperty: the text for `holder[key]`, or `undefined` for none.
function serializeProperty(state: JsonState, key: string, holder: Properties): string | undefined {
  let value = applyToJSON(holder[key], key);
  if (state.replacer !== undefined) {
    value = __vela_call(state.replacer, holder, key, value);
  }
  return serializeValue(state, key, value);
}

function enter(state: JsonState, value: unknown, key: string): void {
  const start = state.stack.indexOf(value);
  if (start >= 0) {
    throw new TypeError(circleText(state, start, key));
  }
  state.stack.push(value);
  state.path.push(key);
}

// The way round a circle, as V8 draws it: from the object at `start` of the stack, by
// its properties (all but the first two and the last are left out when there are many), back
// to it by `key`.
function circleText(state: JsonState, start: number, key: string): string {
  const made = (at: number): string => {
    const maker = (state.stack[at] as Properties).constructor as { name?: unknown } | undefined;
    return typeof maker === "function" && maker.name !== "" ? "object with constructor '" + shownText(maker.name) + "'" : "object";
  };
  const by = (at: number, name: string): string => (__vela_native("isArray", state.stack[at]) ? "index " + name : "property '" + name + "'");
  let text = "Converting circular structure to JSON\n    --> starting at " + made(start);
  const last = state.stack.length - 1;
  for (let at = start + 1; at <= last; at++) {
    if (at === start + 3 && at < last) {
      text += "\n    |     ...";
      at = last;
    }
    text += "\n    |     " + by(at - 1, state.path[at]) + " -> " + made(at);
  }
  return text + "\n    --- " + by(last, key) + " closes the circle";
}

// Throws the errors of the VM's replacer loop: a circle from `start`, or, below 0, a BigInt.
function jsonCircleError(stack: unknown[], path: string[], start: number, key: string): never {
  if (start < 0) {
    throw new TypeError("Do not know how to serialize a BigInt");
  }
  throw new TypeError(circleText({ stack, path, indent: "", gap: "", lines: false, replacer: undefined, keys: undefined }, start, key));
}

// The members of an object or array, laid out with the indentation.
function wrap(state: JsonState, open: string, close: string, partial: string[], stepback: string): string {
  if (partial.length === 0) {
    return open + close;
  }
  if (!state.lines) {
    return open + partial.join(",") + close;
  }
  const separator = ",\n" + state.indent;
  return open + "\n" + state.indent + partial.join(separator) + "\n" + stepback + close;
}

// SerializeJSONObject.
function serializeObject(state: JsonState, value: Properties, name: string): string {
  enter(state, value, name);
  const stepback = state.indent;
  state.indent += state.gap;
  const keys = state.keys !== undefined ? state.keys : enumerableKeys(value);
  const partial: string[] = [];
  for (const key of keys) {
    const text = serializeProperty(state, key, value);
    if (text !== undefined) {
      partial.push(__vela_native("jsonQuote", key) + ":" + (state.lines ? " " : "") + text);
    }
  }
  const out = wrap(state, "{", "}", partial, stepback);
  state.stack.pop();
  state.path.pop();
  state.indent = stepback;
  return out;
}

// SerializeJSONArray.
function serializeArray(state: JsonState, value: unknown[], name: string): string {
  enter(state, value, name);
  const stepback = state.indent;
  state.indent += state.gap;
  const len = toLength(value.length);
  const partial: string[] = [];
  for (let i = 0; i < len; i++) {
    const text = serializeProperty(state, "" + i, value as unknown as Properties);
    partial.push(text === undefined ? "null" : text);
  }
  const out = wrap(state, "[", "]", partial, stepback);
  state.stack.pop();
  state.path.pop();
  state.indent = stepback;
  return out;
}

const JSON = {
  parse(text: unknown, reviver?: unknown): unknown {
    const withReviver = typeof reviver === "function";
    const result: unknown[] | string = __vela_native("jsonParse", stringOf(text), withReviver);
    if (typeof result === "string") {
      if (beginsWith(result, "RangeError: ")) {
        throw new RangeError(result.slice(12));
      }
      throw new SyntaxError(result.slice(13));
    }
    if (!withReviver) {
      return result[0];
    }
    const root = __vela_native("createObject", Object.prototype) as Properties;
    __vela_native("defineProperty", root, "", result[0], 7);
    return internalize(root, "", reviver as Reviver, result[1]);
  },
  stringify(value: unknown, replacer?: unknown, space?: unknown): string | undefined {
    if (replacer === undefined && space === undefined) {
      const converted = applyToJSON(value, "");
      if (!isObject(converted) || typeof converted === "function") {
        return serializePrimitive(converted);
      }
      const state: JsonState = { stack: [], path: [], indent: "", gap: "", lines: false, replacer: undefined, keys: undefined };
      return serializeValue(state, "", converted);
    }
    const state: JsonState = { stack: [], path: [], indent: "", gap: "", lines: false, replacer: undefined, keys: undefined };
    if (typeof replacer === "function") {
      state.replacer = replacer as Replacer;
    } else if (__vela_native("isArray", replacer)) {
      const keys: string[] = [];
      const list = replacer as unknown[];
      const len = toLength(list.length);
      for (let i = 0; i < len; i++) {
        const item = list[i];
        const boxed = primitiveOf(item);
        const named = typeof item === "string" || typeof item === "number" || typeof boxed === "string" || typeof boxed === "number";
        const key = named ? stringOf(item) : undefined;
        if (key !== undefined && keys.indexOf(key) < 0) {
          keys.push(key);
        }
      }
      state.keys = keys;
    }
    const boxedSpace = primitiveOf(space);
    if (typeof boxedSpace === "number") {
      space = toNumber(space);
    } else if (typeof boxedSpace === "string") {
      space = stringOf(space);
    }
    if (typeof space === "number") {
      const count = integerPart(space) > 10 ? 10 : integerPart(space);
      for (let i = 0; i < count; i++) {
        state.gap += " ";
      }
      // V8 starts lines for a part of a space, which indents them by nothing.
      state.lines = space > 0;
    } else if (typeof space === "string") {
      state.gap = space.slice(0, 10);
      state.lines = space !== "";
    }
    if (state.replacer !== undefined) {
      const wrapper = __vela_native("createObject", Object.prototype) as Properties;
      __vela_native("defineProperty", wrapper, "", value, 7);
      return serializeProperty(state, "", wrapper);
    }
    return serializeValue(state, "", applyToJSON(value, ""));
  },
  // A primitive's JSON text that `stringify` writes as it is.
  rawJSON(text: unknown): object {
    const json = stringOf(text);
    const first = __vela_native("charCodeAt", json, 0);
    const last = __vela_native("charCodeAt", json, json.length - 1);
    const white = (c: number): boolean => c === 9 || c === 10 || c === 13 || c === 32;
    if (json === "" || white(first) || white(last)) {
      throw new SyntaxError("Invalid value for JSON.rawJSON");
    }
    const parsed: unknown[] | string = __vela_native("jsonParse", json, false);
    if (typeof parsed === "string") {
      throw new SyntaxError(parsed.slice(13));
    }
    if (isObject(parsed[0])) {
      throw new SyntaxError("Invalid value for JSON.rawJSON");
    }
    const raw = __vela_native("createObject", null) as Properties;
    __vela_native("defineProperty", raw, "rawJSON", json, 7);
    hide(raw, isRawJSONSlot, true);
    setIntegrity(raw, true);
    return raw;
  },
  isRawJSON(value: unknown): boolean {
    return isObject(value) && (value as Properties)[isRawJSONSlot] === true;
  },
};
// For the prelude, whatever a program puts in its place.
const jsonText = JSON.stringify;
hideOwnFunctions(JSON);
__vela_native("defineProperty", JSON, Symbol.toStringTag, "JSON", 4);
