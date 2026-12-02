export function score(sample, threshold) {
    if (sample < threshold) {
        return 1;
    }
    return 3;
}
