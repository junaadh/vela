import { defineBuild } from 'vela:build';

export default defineBuild({
  // `vela build --set unit=fahrenheit`
  options: { unit: ['celsius', 'fahrenheit'] },
  // `#readings`: the data, read when the program is built.
  generate: {
    '#readings': async ({ read }) => ({ readings: JSON.parse(await read('data/readings.json')) }),
  },
  // `#weather`: the C library. native/weather.d.ts says what it has.
  native: {
    '#weather': { header: 'native/weather.h', sources: ['native/*.c'] },
  },
  executables: {
    report: { main: 'src/main.ts' },
  },
});
