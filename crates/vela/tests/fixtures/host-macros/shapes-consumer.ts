import { DECIMALS, Rect, Shape, NumberStack, chosen, later, origin, scale, tag, total, unitName, type Named } from "shapes";

const rect = new Rect(2, 3);
const shape: Shape = rect;
const named: Named = shape;
const words: string = named.name + unitName + shape.describe() + tag("t").text;
const sum: number = total(1) + total(1, 2, 3) + scale(2) + scale(2, 3) + scale(2, null) + DECIMALS + origin().x + chosen();
const joined: Promise<string> = later("a", "b");
new NumberStack().push(sum);

// @ts-expect-error A constant.
DECIMALS = 3;
// @ts-expect-error Rust private.
rect.height;
// @ts-expect-error The first argument is needed.
total();
// @ts-expect-error The rest are numbers.
total(1, "2");
// @ts-expect-error Abstract.
new Shape();
