import { Animal, Cat, Dog, type Named } from "pets";

const dog = new Dog("Pip");
const named: Named = dog;
const animals: Animal[] = [dog, new Cat()];
const names: string[] = animals.map(a => a.describe());
dog.age = dog.inc() + dog.sum(1, 2, 3);
dog.nickname = null;
const nickname: string | undefined = dog.nickname;

class Puppy extends Dog {
    count() { return this.internal(); }
}

// @ts-expect-error Abstract base.
new Animal();
// @ts-expect-error Readonly field.
dog.id = 5;
// @ts-expect-error Static constant.
Dog.LEGS = 3;
// @ts-expect-error Getter without a setter.
named.name = "Fido";
// @ts-expect-error Protected method.
dog.internal();
// @ts-expect-error Private Rust field.
dog.label;
// @ts-expect-error Rest arguments are numbers.
dog.sum("two");
