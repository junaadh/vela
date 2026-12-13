import { validateString, validateObject, validateInteger, validateOneOf, validateSignalName, validateNumber } from 'node:internal/validators';
import { format, inspect } from 'node:internal/util/inspect';
import { codes } from 'node:internal/errors';
export function run(): string {
  const out: string[] = [];
  const t = (label: string, f: () => unknown) => {
    try { out.push(label + '=' + String(f())); } catch (e) { const err = e as Error & { code?: string }; out.push(label + ' ' + err.name + ' ' + err.code + ': ' + err.message); }
  };
  t('str', () => validateString(5, 'path'));
  t('str2', () => validateString('x', 'path'));
  t('obj', () => validateObject(null, 'options'));
  t('arr', () => validateObject([1], 'options'));
  t('int', () => validateInteger(1.5, 'n'));
  t('int2', () => validateInteger(2 ** 60, 'n'));
  t('oneof', () => validateOneOf('c', 'mode', ['a', 'b']));
  t('sig', () => validateSignalName('sigint'));
  t('num', () => validateNumber(NaN, 'x', 0, 10));
  t('fmt', () => format('%s:%d:%i:%j %o', 'a', 42, '7.9', { a: 1 }, 'z'));
  t('insp', () => inspect("it's \n"));
  t('insp2', () => inspect([1, 'a', { b: -0, c: 10n }]));
  t('toString', () => String(new codes.ERR_INVALID_ARG_TYPE('a', 'string', 1)));
  t('inst', () => new codes.ERR_INVALID_ARG_TYPE('a', 'string', new Map()).message);
  t('fn', () => new codes.ERR_INVALID_ARG_TYPE('a', ['string', 'Buffer', 'URL'], function foo() {}).message);
  t('stack', () => { try { validateString(1, 'p'); } catch (e) { return ((e as Error).stack as string).split('\n')[0]; } });
  return out.join('\n');
}
