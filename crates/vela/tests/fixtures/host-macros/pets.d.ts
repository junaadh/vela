declare module "pets" {
  export interface Named {
    get name(): string;
  }
  export abstract class Animal implements Named {
    protected constructor();
    abstract get name(): string;
    abstract speak(): string;
    describe(): string;
  }
  export class Dog extends Animal {
    #private;
    readonly id: number;
    age: number;
    get nickname(): string | undefined;
    set nickname(value: string | undefined | null);
    static readonly LEGS: number;
    constructor(label: string);
    static puppy(): Dog;
    birthday(): void;
    sum(...values: number[]): number;
    inc(by?: number | undefined | null): number;
    protected internal(): number;
    get name(): string;
    speak(): string;
  }
  export class Cat extends Animal {
    constructor();
    get name(): string;
    speak(): string;
    override describe(): string;
  }
}
