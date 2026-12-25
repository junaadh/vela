import { register } from 'node:module'; import { pathToFileURL } from 'node:url'; register('./second.mjs', pathToFileURL('./')); console.log((await import('./b.mjs')).b);
