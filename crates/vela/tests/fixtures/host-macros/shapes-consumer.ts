import { DECIMALS, compose, filter, fold, same, scaler, watch, Rect, Shape, NumberStack, chosen, later, origin, scale, tag, total, unitName, type Keep, type Named, type Point, type Watch } from "shapes";

const rect = new Rect(2, 3);
const shape: Shape = rect;
const named: Named = shape;
const words: string = named.name + unitName + shape.describe() + tag("t").text;
const sum: number = total(1) + total(1, 2, 3) + scale(2) + scale(2, 3) + scale(2, null) + DECIMALS + origin().x + chosen();
const joined: Promise<string> = later("a", "b");
new NumberStack().push(sum);
const keep: Keep = (item, index) => item.length > index;
const kept: string[] = filter(["a"], keep);
const options: Watch = { label: "l", onItem: (name) => name.length };
const point: Point = origin();
const folded: number = fold([point.x], (soFar, item) => soFar + item, (total) => total.toFixed()) + same((n) => n + 1)(2);
const long: (text: string) => boolean = compose((text) => text.length + scaler(2)(1), (size) => size > 2);
const said: string = watch(kept, options) + rect.measure((w, h) => w * h + folded);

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
// @ts-expect-error The result is a boolean.
filter(["a"], (item) => item);
// @ts-expect-error The item is a string.
filter(["a"], (item: number) => true);
// @ts-expect-error Readonly.
options.label = said;
// @ts-expect-error It takes a string.
long(1);
