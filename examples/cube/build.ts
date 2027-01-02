import { defineBuild } from 'vela:build';

export default defineBuild({
  optimize: { runtime: 'none' },
  executables: {
    cube: { main: 'src/main.ts' },
  },
  steps: {
    // `vela build run`
    run: { needs: ['cube'], run: ['dist/cube'] },
  },
});
