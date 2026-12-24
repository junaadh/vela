export function add(a, b) {
  for (let i = 0; i < 1; i++) a = a + b;
  return a;
}

export class Vec {
  constructor(x, y) {
    this.x = x;
    this.y = y;
  }
  len() {
    return Math.sqrt(this.x * this.x + this.y * this.y);
  }
}
