// A cube that turns, with a light on it.
import type { i32 } from 'vela:ffi';
import { Corner, HEIGHT, Screen, WIDTH } from './screen.ts';

// The eight corners of a cube, and the four of them that each face has.
const CORNERS = new Float64Array([
  -1, -1, -1, 1, -1, -1, 1, 1, -1, -1, 1, -1,
  -1, -1, 1, 1, -1, 1, 1, 1, 1, -1, 1, 1,
]);
const FACES = new Uint8Array([0, 1, 2, 3, 5, 4, 7, 6, 4, 0, 3, 7, 1, 5, 6, 2, 4, 5, 1, 0, 3, 2, 6, 7]);
const COLORS = new Float64Array([1, 0.35, 0.3, 0.3, 0.8, 1, 1, 0.8, 0.3, 0.45, 1, 0.5, 0.8, 0.5, 1, 1, 0.6, 0.9]);

class Point {
  x = 0;
  y = 0;
  z = 0;

  /** Corner `index` of the cube, turned. */
  turn(index: i32, sinA: number, cosA: number, sinB: number, cosB: number): void {
    const x = CORNERS[index * 3]!;
    const y = CORNERS[index * 3 + 1]!;
    const z = CORNERS[index * 3 + 2]!;
    const depth = z * cosA - x * sinA;
    this.x = x * cosA + z * sinA;
    this.y = y * cosB - depth * sinB;
    this.z = y * sinB + depth * cosB;
  }
}

/** Where a point is on the screen. */
function project(from: Point, to: Corner): void {
  to.near = 1 / (from.z + 5);
  to.x = WIDTH / 2 + from.x * to.near * HEIGHT * 1.15;
  to.y = HEIGHT / 2 + from.y * to.near * HEIGHT * 1.15;
}

/** Draws the cube as it is after `time` seconds. */
export function draw(screen: Screen, time: number): void {
  screen.clear();
  const sinA = Math.sin(time * 0.9), cosA = Math.cos(time * 0.9);
  const sinB = Math.sin(time * 0.6), cosB = Math.cos(time * 0.6);
  const points = [new Point(), new Point(), new Point(), new Point()];
  const corners = [new Corner(), new Corner(), new Corner(), new Corner()];
  for (let face = 0; face < 6; face++) {
    for (let i = 0; i < 4; i++) {
      const point = points[i]!, corner = corners[i]!;
      point.turn(FACES[face * 4 + i]!, sinA, cosA, sinB, cosB);
      project(point, corner);
      corner.u = i === 1 || i === 2 ? 1 : 0;
      corner.v = i >= 2 ? 1 : 0;
    }
    const [a, b, c, d] = corners;
    const light = brightness(points[0]!, points[1]!, points[3]!);
    const red = COLORS[face * 3]!, green = COLORS[face * 3 + 1]!, blue = COLORS[face * 3 + 2]!;
    screen.triangle(a!, b!, c!, red, green, blue, light);
    screen.triangle(a!, c!, d!, red, green, blue, light);
  }
}

/** How much light falls on the face that has these corners: the light is up, to the left and behind the viewer. */
function brightness(a: Point, b: Point, d: Point): number {
  const ax = b.x - a.x, ay = b.y - a.y, az = b.z - a.z;
  const bx = d.x - a.x, by = d.y - a.y, bz = d.z - a.z;
  const x = ay * bz - az * by;
  const y = az * bx - ax * bz;
  const z = ax * by - ay * bx;
  const size = Math.hypot(x, y, z);
  const towards = (x * 0.4 + y * 0.5 + z * 0.77) / size;
  return 0.15 + 0.85 * Math.max(0, towards);
}
