// Prints the bits of what the functions of objects.ts give, one after another; objects.c does the same.
import { Page, far, fill, turn } from './objects.ts';
import { Point } from './point.ts';
const f = new Float64Array(1), u = new BigUint64Array(f.buffer);
const show = (x) => { f[0] = x; console.log(u[0].toString(16)); };
for (let seed = 0; seed < 300; seed++) show(turn(Math.imul(seed, 2654435761) >>> 0));
const points = Array.from({ length: 5 }, () => new Point());
show(fill(points, 0.75)); for (const p of points) show(far(p));
const page = new Page(); page.take(9); show(page.sum());
