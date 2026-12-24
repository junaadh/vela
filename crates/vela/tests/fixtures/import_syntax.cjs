// What may not be written around an import().
const vm = require('node:vm');
for (const source of [
  "import(...['x']);",
  "import('x', ...[]);",
  "with ({}) { import(...['x']); }",
  "() => { with (import(...['x'])) {} };",
  "new import('x');",
  "with (new import('x')) {}",
  'import();',
  "import('x', {}, 'y');",
  "() => new (import('x'))();",
  "() => new (import('x').y)();",
  "() => import('x').then(...[]);",
  "() => new x(import('x'));",
  "() => new x[import('x')]();",
  "() => import('x', {},);",
]) {
  let result = 'fine';
  try {
    new vm.Script(source);
  } catch (error) {
    result = error.name;
  }
  console.log(source, result);
}
