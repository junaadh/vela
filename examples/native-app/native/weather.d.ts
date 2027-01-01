// The functions of weather.h, as the program sees them. `vela build` checks one against the other.
import type { usize } from 'vela:ffi';

export function average(values: Float64Array, count: usize): number;
export function highest(values: Float64Array, count: usize): number;
export function verdict(celsius: number): string;
