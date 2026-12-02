import { weight } from "telemetry_host";
import { score } from "./telemetry.js";

export function run(batches: number, width: number) {
    let total: number = 0;
    let sample: number = 0;
    let batch: number = 0;
    let category: number = 0;
    while (batch < batches) {
        let route = "api";
        if (0 < category) {
            route = "worker";
        }
        if (1 < category) {
            route = "sync";
        }

        const threshold: number = weight(route);
        let i: number = 0;
        while (i < width) {
            sample = sample + 17;
            if (255 < sample) {
                sample = sample - 256;
            }
            total = total + score(sample, threshold);
            i = i + 1;
        }

        category = category + 1;
        if (2 < category) {
            category = 0;
        }
        batch = batch + 1;
    }
    return total;
}
