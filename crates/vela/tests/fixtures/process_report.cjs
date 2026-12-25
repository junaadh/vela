'use strict';
// Diagnostic reports: their layout, their switches and names, and what makes one. The children get
// an environment of one made-up variable, so nothing of the machine's gets into the output.
const { spawnSync } = require('node:child_process');
const { mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, watch, watchFile } = require('node:fs');
const { createServer } = require('node:net');
const { tmpdir } = require('node:os');
const { join } = require('node:path');

const asked = {
  layout() {
    // The names and the types of what is in it; of an array, what its first element is like.
    const layout = (value) => {
      if (Array.isArray(value)) return value.length === 0 ? [] : [layout(value[0])];
      if (value === null || typeof value !== 'object') return value === null ? 'null' : typeof value;
      return Object.fromEntries(Object.entries(value).map(([key, value]) => [key, layout(value)]));
    };
    const report = process.report.getReport();
    // Vela has no stack of V8's or of its own native frames to show, and other components.
    delete report.nativeStack;
    delete report.sharedObjects;
    report.header.componentVersions = typeof report.header.componentVersions.node;
    report.header.commandLine = report.header.commandLine.length;
    // Vela's says no address of Node's source.
    report.header.release = report.header.release.name;
    report.header.glibcVersionRuntime = report.header.glibcVersionCompiler = undefined;
    report.javascriptHeap.heapSpaces = Object.entries(report.javascriptHeap.heapSpaces).map(([name, space]) => [name, Object.keys(space).join()]);
    // A number, or "unlimited".
    report.userLimits = Object.entries(report.userLimits).map(([name, limit]) => `${name}: ${Object.keys(limit)}`).join('; ');
    const { libuv, environmentVariables, header: { event, trigger, filename, dumpEventTime, dumpEventTimeStamp, reportVersion } } = report;
    delete report.libuv;
    delete report.environmentVariables;
    console.log(report.userLimits);
    console.log(JSON.stringify(layout(report), null, 1));
    console.log(report.javascriptHeap.heapSpaces.map((space) => space.join(': ')).join('\n'));
    console.log(event, trigger, filename, reportVersion, /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/.test(dumpEventTime), /^\d{13}$/.test(dumpEventTimeStamp));
    console.log(environmentVariables.MADE_UP, libuv.at(-1).type, Object.keys(libuv.at(-1)).join());
  },
  errors() {
    const stack = (error) => {
      const { message, stack, errorProperties } = process.report.getReport(error).javascriptStack;
      console.log(JSON.stringify({ message, stack: stack?.slice(0, 1).map((line) => line.replace(/\(.*[/\\]/, '(')), errorProperties }));
    };
    const typed = Object.assign(new TypeError('of a type'), { code: 'E_MADE_UP', n: 1, o: {}, s: Symbol('no') });
    stack(Object.defineProperty(typed, 'bad', { enumerable: true, get() { throw 1; } }));
    stack({ stack: 'one\n  two\n three', message: 'left out', more: null });
    stack({ stack: 5, name: 'x' });
    stack({ get stack() { throw new Error('unread'); } });
    stack(Object.assign(new Error('several\nlines'), { a: 'quote " and \\ and \t' }));
    for (const wrong of [1, null, 'text']) {
      try {
        process.report.getReport(wrong);
      } catch (error) {
        console.log(error.code, error.message);
      }
    }
  },
  members() {
    console.log(Object.getOwnPropertyDescriptors(process.report));
    for (const [name, ...values] of [
      ['directory', 5, 'made/up'], ['filename', {}, 'one.json'], ['signal', 'SIGNOT', 5, 'sigterm', 'SIGTERM'],
      ['compact', 1, true], ['excludeNetwork', 'yes', true], ['excludeEnv', null, true],
      ['reportOnFatalError', 0, true], ['reportOnSignal', 0, true], ['reportOnUncaughtException', 0, true],
    ]) {
      for (const value of [undefined, ...values]) {
        try {
          if (value !== undefined) process.report[name] = value;
          console.log(name, process.report[name]);
        } catch (error) {
          console.log(name, error.name, error.code, error.message);
        }
      }
    }
    console.log(process.listenerCount('SIGTERM'));
    process.report.reportOnSignal = false;
    console.log(process.listenerCount('SIGTERM'), Object.keys(require('node:process')).includes('report'));
  },
  files() {
    const named = (name) => name.replace(/\d{8}\.\d{6}\.\d+/, 'DATE.TIME.PID');
    const { report } = process;
    console.log(named(report.writeReport()), named(report.writeReport()), report.writeReport('named.json'));
    console.log(report.writeReport(new Error('first')).length > 0, report.writeReport('second.json', new RangeError('second')));
    console.log(JSON.stringify(report.writeReport('no/such/folder.json')));
    report.compact = true;
    report.excludeEnv = true;
    report.excludeNetwork = true;
    report.writeReport('compact.json');
    for (const name of readdirSync('.').sort()) {
      const text = readFileSync(name, 'utf8');
      const { header, javascriptStack, environmentVariables } = JSON.parse(text);
      console.log(named(name), header.filename === name, header.event, header.trigger, javascriptStack.message, environmentVariables?.MADE_UP,
                  'networkInterfaces' in header, text.split('\n').length > 9, JSON.stringify(text.slice(-3)));
    }
  },
  handles() {
    const server = createServer().listen(0, '127.0.0.1', () => {
      const file = process.argv[1];
      const watcher = watch(file).unref();
      watchFile(file, { interval: 5000 }, () => {}).unref();
      setTimeout(() => {}, 60_000).unref();
      const wanted = new Set(['tcp', 'fs_event', 'fs_poll']);
      const { port } = server.address();
      for (const handle of process.report.getReport().libuv.filter(({ type }) => wanted.has(type)).sort((a, b) => a.type < b.type ? -1 : 1)) {
        const { type, is_active, is_referenced, localEndpoint, remoteEndpoint, filename, readable, writable, writeQueueSize } = handle;
        console.log(type, is_active, is_referenced, localEndpoint?.ip4, localEndpoint?.port === port, remoteEndpoint, filename === file, readable, writable, writeQueueSize);
      }
      watcher.close();
      server.close();
    });
  },
  uncaught() {
    throw Object.assign(new Error('not caught'), { code: 'E_MADE_UP' });
  },
  thrownText() {
    throw 'only text';
  },
};

if (process.argv.length > 2) {
  asked[process.argv[2]]();
} else {
  const folder = realpathSync(mkdtempSync(join(tmpdir(), 'vela-report-')));
  const run = (flags, name) => {
    const { status, stdout, stderr } = spawnSync(process.execPath, [...flags, __filename, name], {
      cwd: folder, encoding: 'utf8', env: { MADE_UP: 'a "value"' },
    });
    console.log('==', name, flags.join(' ').replaceAll(folder, 'FOLDER'), status);
    return { stdout, stderr };
  };
  for (const name of ['layout', 'errors', 'members', 'files', 'handles']) console.log(run([], name).stdout);
  const words = (stderr) => stderr.split('\n').filter((line) => /report/i.test(line) && !line.includes(__filename)).map((line) => line.replaceAll(folder, 'FOLDER'));
  for (const name of ['uncaught', 'thrownText']) {
    const { stderr } = run(['--report-uncaught-exception', '--report-filename=thrown.json', `--report-directory=${folder}`], name);
    const { header, javascriptStack } = JSON.parse(readFileSync(join(folder, 'thrown.json'), 'utf8'));
    console.log(words(stderr), header.event, header.trigger, header.filename, javascriptStack.message, javascriptStack.errorProperties);
  }
  const { stdout } = run(['--report-uncaught-exception', '--report-compact', '--report-exclude-env', '--report-exclude-network', '--report-filename=stdout'], 'uncaught');
  const { header, javascriptStack, environmentVariables } = JSON.parse(stdout);
  console.log(header.filename, stdout.split('\n').length, javascriptStack.message, environmentVariables, header.networkInterfaces);
  console.log(run(['--report-dir=there', '--report-signal=SIGHUP', '--report-on-signal', '--report-on-fatalerror'], 'members').stdout.split('\n').filter((line) => /^(directory|signal|reportOn)/.test(line)));
  rmSync(folder, { recursive: true });
}
