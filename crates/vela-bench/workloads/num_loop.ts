function run(n: number) {
    let s: number = 0;
    let i: number = 0;
    while (i < n) {
        s = s + i * 2;
        i = i + 1;
    }
    return s;
}
