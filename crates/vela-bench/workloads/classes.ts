class Vec2 {
  x: number;
  y: number;
  constructor(x: number, y: number) {
    this.x = x;
    this.y = y;
  }
  dot(other: Vec2): number {
    return this.x * other.x + this.y * other.y;
  }
}

function run(n: number) {
  const unit = new Vec2(1, 2);
  let total = 0;
  let i = 0;
  while (i < n) {
    const v = new Vec2(i, 1);
    total = total + v.dot(unit);
    i = i + 1;
  }
  return total;
}
