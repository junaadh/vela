// Flags: --random-seed=17
// V8's numbers.
const some = () => [Math.random(), Math.random(), Math.random()];
console.log(some());
for (let i = 0; i < 200; i++) Math.random();
console.log(some());
