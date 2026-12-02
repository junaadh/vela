function run(n: number) {
    let total: number = 0;
    const step = (x: number) => x + 3;
    let i: number = 0;
    while (i < n) {
        total = step(total);
        i = i + 1;
    }
    return total;
}
