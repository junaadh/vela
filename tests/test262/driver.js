'use strict';
// Runs one test262 test in Vela; started by crates/vela/tests/test262.rs, one process a test.
// argv[2] is the job as JSON: { file, harness, includes, strict, module, raw, async, negative }.
// The harness files and the test are evaluated as scripts (vm.runInThisContext), as test262
// requires: sloppy unless the test is run strict, global var and function declarations, this
// is the global object. A module test is imported instead. Prints "Test262:Fail <reason>" and
// exits 1 when the test fails; an async test passes when it prints Test262:AsyncTestComplete.
const vm = require('vm');
const fs = require('fs');
const path = require('path');
const { pathToFileURL } = require('url');

const job = JSON.parse(process.argv[2]);

// test262 hosts don't fail a test for a rejection no one handled; Node's default would.
process.on('unhandledRejection', () => {});

// import() in a script resolves from the script's file, as in Node's main context.
const scriptOptions = (filename) => ({
  filename,
  importModuleDynamically: vm.constants && vm.constants.USE_MAIN_CONTEXT_DEFAULT_LOADER,
});

function makeHost(run, global, createContext) {
  const host = {
    global,
    gc() {
      if (typeof globalThis.gc === 'function') return globalThis.gc();
      throw new Test262Error('gc is not exposed');
    },
    evalScript(source) {
      return run(source);
    },
    createRealm() {
      const context = vm.createContext();
      const realmGlobal = vm.runInContext('this', context);
      const realm = makeHost((source) => vm.runInContext(source, context), realmGlobal, true);
      realmGlobal.print = print;
      realmGlobal.$262 = realm;
      return realm;
    },
    detachArrayBuffer(buffer) {
      structuredClone(buffer, { transfer: [buffer] });
      return null;
    },
    agent: undefined,
  };
  return host;
}

function print(...values) {
  console.log(values.join(' '));
}

globalThis.print = print;
globalThis.$262 = makeHost((source) => vm.runInThisContext(source), globalThis);

function nameOf(error) {
  if (error !== null && (typeof error === 'object' || typeof error === 'function')) {
    const ctor = error.constructor;
    if (typeof ctor === 'function' && typeof ctor.name === 'string') return ctor.name;
  }
  return typeof error;
}

function describe(error) {
  let message = '';
  try {
    message = error !== null && typeof error === 'object' && 'message' in error ? String(error.message) : String(error);
  } catch {
    message = '(no message)';
  }
  return nameOf(error) + ': ' + message;
}

function fail(reason) {
  console.log('Test262:Fail ' + reason);
  process.exitCode = 1;
}

// phase: where the error came up: parse, resolution or runtime. A module's phase can't be
// told apart through import(), so for modules only the error's type is checked.
function threw(error, phase) {
  const negative = job.negative;
  if (!negative) return fail(phase + ' ' + describe(error));
  if (!job.module && negative.phase !== phase) {
    return fail('expected ' + negative.type + ' at ' + negative.phase + ', got ' + describe(error) + ' at ' + phase);
  }
  if (nameOf(error) !== negative.type) {
    return fail('expected ' + negative.type + ', got ' + describe(error));
  }
}

function finished() {
  if (job.negative) fail('expected ' + job.negative.type + ' at ' + job.negative.phase + ', nothing thrown');
}

const harness = [];
if (!job.raw) harness.push('assert.js', 'sta.js');
if (job.async) harness.push('doneprintHandle.js');
for (const name of job.includes) if (!harness.includes(name)) harness.push(name);
for (const name of harness) {
  const file = path.join(job.harness, name);
  try {
    vm.runInThisContext(fs.readFileSync(file, 'utf8'), scriptOptions(file));
  } catch (error) {
    fail('harness ' + name + ': ' + describe(error));
    process.exit(1);
  }
}

if (job.module) {
  import(pathToFileURL(job.file).href).then(finished, (error) => threw(error, 'runtime'));
} else {
  let source = fs.readFileSync(job.file, 'utf8');
  if (job.strict) source = '"use strict";\n' + source;
  let script;
  try {
    script = new vm.Script(source, scriptOptions(job.file));
  } catch (error) {
    threw(error, 'parse');
    script = undefined;
  }
  if (script !== undefined) {
    try {
      script.runInThisContext();
      finished();
    } catch (error) {
      threw(error, 'runtime');
    }
  }
}
