// The frames under a generator's body, a tick and a microtask. Run by node_cli.rs, whose
// expected output is Node's.
"use strict";

const names = (label) => {
  const before = Error.prepareStackTrace;
  Error.prepareStackTrace = (_, sites) =>
    sites.map((site) => [
      site.getFunctionName(), site.getTypeName(), site.getMethodName(), site.isAsync(), site.isToplevel(),
      (site.getFileName() ?? "").replace(/.*\//, ""),
    ].join(" "));
  const sites = new Error().stack.slice(1);
  Error.prepareStackTrace = before;
  console.log(label, sites);
};
globalThis.names = names;

const GeneratorFunction = Object.getPrototypeOf(function* () {}).constructor;
const AsyncFunction = (async () => {}).constructor;

const second = (error) => error.stack.split("\n")[2];
const nexts = {
  made: new GeneratorFunction("throw new Error('made')"),
  inside: new GeneratorFunction("function* inner() { throw new Error('inner'); } inner().next();"),
  written: function* () { throw new Error("written"); },
  called: function* anonymous() { throw new Error("called"); },
  evaluated: (0, eval)("(function* () { throw new Error('evaluated'); })"),
};
for (const [name, make] of Object.entries(nexts)) {
  try {
    make().next();
  } catch (error) {
    console.log(name, second(error));
  }
}

async function named() {
  await null;
  names("async function");
}

setTimeout(async () => {
  await null;
  names("microtask alone");
  setTimeout(async () => {
    process.nextTick(() => {
      names("tick");
      queueMicrotask(() => names("microtask of a tick"));
    });
    await null;
    names("microtask before a tick's");
    await new Promise((resolve) => process.nextTick(resolve));
    names("after a tick");
    await named();
    await new AsyncFunction("names('made'); await null; names('made, resumed');")();
    Promise.resolve().then(() => names("then"));
  }, 1);
}, 1);
