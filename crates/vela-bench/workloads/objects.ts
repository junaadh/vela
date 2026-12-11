function run(n: number) {
  let total = 0;
  let i = 0;
  while (i < n) {
    const p = { x: i, y: 2 };
    p.x = p.x + p.y;
    total = total + p.x;
    i = i + 1;
  }
  return total;
}
