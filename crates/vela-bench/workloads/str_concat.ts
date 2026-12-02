function run(n: number) {
    let last: string = "";
    let i: number = 0;
    while (i < n) {
        last = "item-" + i;
        i = i + 1;
    }
    return last;
}
