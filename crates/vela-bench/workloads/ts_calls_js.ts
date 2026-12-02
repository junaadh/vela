import { scale } from "./scale.js";

function run(n: number) {
    let total: number = 0;
    let i: number = 0;
    while (i < n) {
        total = total + scale(i);
        i = i + 1;
    }
    return total;
}
