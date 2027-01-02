// A picture, and triangles on it: what is nearer hides what is behind.

export const WIDTH = 320;
export const HEIGHT = 192;

/** A corner of a triangle: where it is on the screen, how near, and where on its face. */
export class Corner {
  x = 0;
  y = 0;
  /** One divided by how far away it is, which is even across a flat face on the screen. */
  near = 0;
  u = 0;
  v = 0;
}

export class Screen {
  red = new Float32Array(WIDTH * HEIGHT);
  green = new Float32Array(WIDTH * HEIGHT);
  blue = new Float32Array(WIDTH * HEIGHT);
  near = new Float32Array(WIDTH * HEIGHT);

  clear(): void {
    for (let y = 0; y < HEIGHT; y++) {
      const sky = 0.02 + (0.1 * y) / HEIGHT;
      for (let x = 0; x < WIDTH; x++) {
        const at = y * WIDTH + x;
        this.red[at] = sky * 0.6;
        this.green[at] = sky * 0.7;
        this.blue[at] = sky * 1.6;
        this.near[at] = 0;
      }
    }
  }

  /** Draws a triangle with a pattern of squares, lit by `light`. */
  triangle(a: Corner, b: Corner, c: Corner, red: number, green: number, blue: number, light: number): void {
    const area = edge(a, b, c.x, c.y);
    // Seen from behind.
    if (area <= 0) return;
    const left = Math.max(0, Math.floor(Math.min(a.x, b.x, c.x))) | 0;
    const right = Math.min(WIDTH - 1, Math.ceil(Math.max(a.x, b.x, c.x))) | 0;
    const top = Math.max(0, Math.floor(Math.min(a.y, b.y, c.y))) | 0;
    const bottom = Math.min(HEIGHT - 1, Math.ceil(Math.max(a.y, b.y, c.y))) | 0;
    for (let y = top; y <= bottom; y++) {
      for (let x = left; x <= right; x++) {
        const wa = edge(b, c, x + 0.5, y + 0.5) / area;
        const wb = edge(c, a, x + 0.5, y + 0.5) / area;
        const wc = 1 - wa - wb;
        if (wa < 0 || wb < 0 || wc < 0) continue;
        const near = wa * a.near + wb * b.near + wc * c.near;
        const at = y * WIDTH + x;
        if (near <= this.near[at]!) continue;
        this.near[at] = near;
        const u = (wa * a.u * a.near + wb * b.u * b.near + wc * c.u * c.near) / near;
        const v = (wa * a.v * a.near + wb * b.v * b.near + wc * c.v * c.near) / near;
        const dark = (Math.floor(u * 4) + Math.floor(v * 4)) % 2 === 0;
        const shade = dark ? light * 0.45 : light;
        this.red[at] = red * shade;
        this.green[at] = green * shade;
        this.blue[at] = blue * shade;
      }
    }
  }
}

/** Twice the area of the triangle from `a` to `b` to a point: above 0 on one side of the line, below on the other. */
function edge(a: Corner, b: Corner, x: number, y: number): number {
  return (b.x - a.x) * (y - a.y) - (b.y - a.y) * (x - a.x);
}
