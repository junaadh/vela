// Each file of a cycle through `require` as the main one.
const { spawnSync } = require('child_process');
const names = [
  'a.mjs', 'b.cjs', 'requires_a.cjs', 'requires_b.cjs',
  'three_a.mjs', 'three_b.cjs', 'three_c.mjs', 'linked_b.cjs', 'linked_c.mjs', 'asks_importer.mjs', 'asks.mjs', 'imports_asks.cjs',
];
for (const name of names) {
  const { status, stdout, stderr } = spawnSync(process.execPath, [__dirname + '/' + name], { encoding: 'utf8' });
  const said = stderr.split('\n').find((line) => line.includes('in a cycle'));
  console.log(name, status, stdout, said?.replace(/^Error( \[ERR_REQUIRE_CYCLE_MODULE\])?/, 'Error').replaceAll(__dirname, '.'), stderr.includes('ERR_REQUIRE_CYCLE_MODULE'));
}
