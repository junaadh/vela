function run(n: number) {
  const a = [];
  let i = 0;
  while (i < n) {
    a.push(i);
    i = i + 1;
  }
  let total = 0;
  for (const x of a) {
    total = total + x;
  }
  let j = 0;
  while (j < a.length) {
    total = total + a[j];
    j = j + 1;
  }
  return total;
}
