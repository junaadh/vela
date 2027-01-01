import { unit } from '#options';
import { readings } from '#readings';
import { average, highest, verdict } from '#weather';

const celsius = new Float64Array(readings);

function shown(degrees: number): string {
  return unit === 'celsius' ? `${degrees.toFixed(1)} C` : `${((degrees * 9) / 5 + 32).toFixed(1)} F`;
}

const mean = average(celsius, celsius.length);
console.log(`${celsius.length} readings`);
console.log(`average ${shown(mean)}, ${verdict(mean)}`);
console.log(`highest ${shown(highest(celsius, celsius.length))}`);
