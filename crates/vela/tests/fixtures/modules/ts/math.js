export function add(a, b) {
  return a + b;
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
