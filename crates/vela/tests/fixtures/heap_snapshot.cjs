// v8.getHeapSnapshot and v8.writeHeapSnapshot, and the flags for them: that the text is V8's format,
// and what an object of the program looks like in it. Sizes and ids are the engine's own.
const assert = require('node:assert');
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const v8 = require('node:v8');

const folder = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'heap-snapshot-'));
process.on('exit', () => fs.rmSync(folder, { recursive: true }));

/** The nodes of a snapshot, each with its edges; every number in it is checked. */
function parse(text) {
  const dump = JSON.parse(text);
  const { meta, node_count: nodeCount, edge_count: edgeCount } = dump.snapshot;
  const [nodeTypes] = meta.node_types;
  const [edgeTypes] = meta.edge_types;
  const nodeFields = meta.node_fields.length;
  const edgeFields = meta.edge_fields.length;
  assert.strictEqual(dump.nodes.length, nodeCount * nodeFields);
  assert.strictEqual(dump.edges.length, edgeCount * edgeFields);
  const nodes = [];
  const ids = new Set();
  let at = 0;
  for (let i = 0; i < dump.nodes.length; i += nodeFields) {
    const [type, name, id, size, count] = dump.nodes.slice(i, i + nodeFields);
    assert(nodeTypes[type] && typeof dump.strings[name] === 'string' && size >= 0);
    ids.add(id);
    const edges = [];
    for (const end = at + count * edgeFields; at < end; at += edgeFields) {
      const kind = edgeTypes[dump.edges[at]];
      const named = kind !== 'element' && kind !== 'hidden';
      const label = named ? dump.strings[dump.edges[at + 1]] : dump.edges[at + 1];
      const to = dump.edges[at + 2];
      assert(label !== undefined && to % nodeFields === 0 && to < dump.nodes.length);
      edges.push({ kind, label, to: to / nodeFields });
    }
    nodes.push({ type: nodeTypes[type], name: dump.strings[name], edges });
  }
  assert.strictEqual(at, dump.edges.length);
  assert.strictEqual(ids.size, nodes.length);
  return { nodes, fields: [meta.node_fields, meta.edge_fields, nodeTypes, edgeTypes] };
}

function show({ nodes }, type, name) {
  const found = nodes.filter((node) => node.type === type && node.name === name);
  console.log(type, name, found.length);
  for (const { kind, label, to } of found[0]?.edges ?? []) {
    if (kind === 'property' && label !== '__proto__') console.log('  ', kind, label, '->', nodes[to].type, nodes[to].name);
  }
}

class Parcel {
  #hidden = { secret: true };
  count = 1234;
  half = 0.5;
  label = 'to "me"\né中';
  big = 12345678901234567890n;
  tag = Symbol('tag');
  [Symbol.for('key')] = 'by symbol';
  send = () => this.#hidden;
  map = new Map();
  bytes = new Uint8Array(9);
  nothing = null;
  absent = undefined;
  yes = true;
}
globalThis.parcel = new Parcel();
globalThis.sparse = [];
sparse[2e9] = new (class Far {})();
globalThis.holder = new (class Holder { self = this; })();

async function text(options) {
  const chunks = [];
  for await (const chunk of v8.getHeapSnapshot(options)) {
    assert(Buffer.isBuffer(chunk) && chunk.length <= 65536);
    chunks.push(chunk);
  }
  return Buffer.concat(chunks).toString();
}

const isSnapshot = (name) => /^Heap\.\d{8}\.\d{6}\.\d+\.0\.\d{3}\.heapsnapshot$/.test(name);

function run(flags, program) {
  const child = spawnSync(process.execPath, [...flags, '-e', program], { cwd: folder, encoding: 'utf8' });
  console.log(flags.join(' '), child.status, child.stdout.trim());
  for (const name of fs.readdirSync(folder, { recursive: true })) {
    if (!name.endsWith('.heapsnapshot')) continue;
    const file = path.join(folder, name);
    const { nodes } = parse(fs.readFileSync(file, 'utf8'));
    console.log('  ', path.dirname(name), isSnapshot(path.basename(name)), nodes.some((node) => node.name === 'Parcel'));
    fs.rmSync(file);
  }
}

(async () => {
  const plain = parse(await text());
  console.log(plain.fields);
  show(plain, 'object', 'Parcel');
  show(plain, 'object', 'Holder');
  console.log('sparse', plain.nodes.some(({ name, edges }) =>
    name === 'Array' && edges.some(({ kind, label, to }) => kind === 'element' && label === 2e9 && plain.nodes[to].name === 'Far')));
  const numbers = parse(await text({ exposeNumericValues: true }));
  show(numbers, 'object', 'Parcel');

  const file = path.join(folder, 'one');
  console.log(v8.writeHeapSnapshot(file) === file, (fs.statSync(file).mode & 0o777).toString(8));
  show(parse(fs.readFileSync(file, 'utf8')), 'object', 'Holder');
  fs.rmSync(file);

  const failing = [
    () => v8.writeHeapSnapshot(folder),
    () => v8.writeHeapSnapshot(path.join(folder, 'none', 'x')),
    () => v8.writeHeapSnapshot(1),
    () => v8.writeHeapSnapshot('a\0b'),
    () => v8.writeHeapSnapshot('x', null),
    () => v8.getHeapSnapshot(1),
    () => v8.getHeapSnapshot({ exposeInternals: 1 }),
    () => v8.getHeapSnapshot({ exposeNumericValues: 'x' }),
    () => v8.setHeapSnapshotNearHeapLimit(0),
    () => v8.setHeapSnapshotNearHeapLimit('x'),
  ];
  for (const call of failing) {
    try {
      console.log(call());
    } catch (error) {
      console.log(error.name, error.code, error.syscall, error.message.replaceAll(folder, '<folder>'));
    }
  }

  const parcel = 'class Parcel {} globalThis.parcel = new Parcel();';
  run([], `${parcel} require('v8').writeHeapSnapshot();`);
  const signalled = (where) => `${parcel} console.log(process.listenerCount('SIGUSR2')); process.kill(process.pid, 'SIGUSR2');
    (function wait() { require('fs').readdirSync('${where}').some((name) => name.startsWith('Heap')) || setImmediate(wait); })();`;
  run(['--heapsnapshot-signal=SIGUSR2'], signalled('.'));
  fs.mkdirSync(path.join(folder, 'in'));
  run(['--heapsnapshot-signal', 'SIGUSR2', '--diagnostic-dir=in'], signalled('in'));
  run(['--permission', '--allow-fs-read=*'], `const v8 = require('v8');
    for (const call of [() => v8.writeHeapSnapshot('x'), () => v8.writeHeapSnapshot(), () => v8.setHeapSnapshotNearHeapLimit(1)]) {
      try { call(); } catch (error) { console.log(error.code, error.permission, error.resource === process.cwd()); }
    }`);
  const grow = `${parcel} const kept = []; (function grow() { kept.push(new Array(1e4).fill({})); setImmediate(grow); })();`;
  const full = ['--max-old-space-size=60', '--diagnostic-dir=in'];
  for (const [flags, program] of [
    [['--heapsnapshot-near-heap-limit=1'], grow],
    [[], `require('v8').setHeapSnapshotNearHeapLimit(1); ${grow}`],
  ]) {
    const child = spawnSync(process.execPath, [...full, ...flags, '-e', program], { cwd: folder, encoding: 'utf8' });
    const written = child.stderr.match(/^Wrote snapshot to in\/Heap\..*$/gm)?.length;
    const names = fs.readdirSync(path.join(folder, 'in'));
    console.log(child.status !== 0, written, names.length, names.every((name) => {
      const { nodes } = parse(fs.readFileSync(path.join(folder, 'in', name), 'utf8'));
      fs.rmSync(path.join(folder, 'in', name));
      return isSnapshot(name) && nodes.some((node) => node.name === 'Parcel');
    }));
  }
})();
