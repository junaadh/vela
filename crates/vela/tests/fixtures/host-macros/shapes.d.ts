declare module "shapes" {
  /** Whether an item stays. */
  export type Keep = (item: string, index: number) => boolean;
  export interface Point {
    x: number;
    y: number;
  }
  export interface Watch {
    readonly label: string;
    onItem?: (itemName: string) => void;
  }
  export interface Named {
    get name(): string;
  }
  export abstract class Shape implements Named {
    protected constructor();
    abstract get name(): string;
    abstract area(): number;
    describe(): string;
  }
  /** A rectangle. */
  export class Rect extends Shape {
    #private;
    readonly id: number;
    width: number;
    constructor(width: number, height: number);
    measure(by: (width: number, height: number) => number): number;
    get name(): string;
    area(): number;
    override describe(): string;
  }
  /** Nothing but a field. */
  export class Tag {
    private constructor();
    text: string;
  }
  export class NumberStack {
    constructor();
    push(item: number): number;
  }
  /** How many decimals a size has. */
  export const DECIMALS: number;
  export const unitName: string;
  export function chosen(): number;
  /** First `first`, then `second`. */
  export function compose(first: (text: string) => number, second: (size: number) => boolean): (text: string) => boolean;
  export function filter(items: string[], keep: Keep): string[];
  export function fold(items: number[], step: (soFar: number, item: number) => number, done?: ((arg0: number) => void) | undefined | null): number;
  export function later(...parts: string[]): Promise<string>;
  export function origin(): Point;
  /** The same function. */
  export function same(change: (value: number) => number): (value: number) => number;
  export function scale(by: number, times?: number | undefined | null): number;
  /** Multiplies by `by`, and counts how often it did. */
  export function scaler(by: number): (value: number) => number;
  /** @deprecated use total */
  export function sum2(a: number, b: number): number;
  export function tag(text: string): Tag;
  /** The sum of all. */
  export function total(first: number, ...others: number[]): number;
  export function watch(items: string[], watch: Watch): string;
}
