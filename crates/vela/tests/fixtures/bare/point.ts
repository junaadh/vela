export class Point {
  x = 0;
  y = -2.5;
  move(x: number, y: number): void { this.x += x; this.y += y; }
}
