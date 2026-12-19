import { createContext, runInContext } from 'node:vm';

const target = Object.defineProperty({}, 'hidden', { value: 42 });
const context = createContext(new Proxy(target, {
  getOwnPropertyDescriptor() { throw new Error('unexpected descriptor lookup'); },
  ownKeys() { throw new Error('unexpected enumeration'); },
}));
const empty = runInContext('  \n', context);
const answer = runInContext('hidden', createContext(target));
const result = [String(empty), answer].join('|');
result;
