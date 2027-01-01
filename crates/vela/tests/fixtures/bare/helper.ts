export const SCALE = 1 / 8;
export function clamp(x: number, low: number, high: number): number { if (x < low) return low; else if (x > high) return high; return x; }
