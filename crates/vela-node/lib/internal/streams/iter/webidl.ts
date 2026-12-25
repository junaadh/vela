// Ported from Node.js v26.12.1, lib/internal/streams/iter/webidl.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`.

import {
  converters as baseConverters,
  convertToInt,
  createDictionaryConverter,
  createEnumConverter,
  createSequenceConverter,
  type ConversionOptions,
  type Converter,
  type DictionaryMember,
  type SequenceConverter,
} from 'node:internal/webidl';
// Load AbortSignal to register its Web IDL converter in baseConverters.
import 'node:internal/abort_controller';
import { isUint8Array } from 'node:internal/util/types';

// The members the options may have (Vela: Node's are only in its documentation).
export type { WriteOptions } from 'node:internal/streams/iter/types';
import type { AbortSignal } from 'node:internal/abort_controller';
import type {
  BackpressurePolicy,
  WriteOptions,
  WriterChunk,
} from 'node:internal/streams/iter/types';

export type PullOptions = WriteOptions;
export type MergeOptions = WriteOptions;
export type PushStreamOptions = WriteOptions & {
  budget?: number;
  backpressure?: BackpressurePolicy;
};
export type BroadcastOptions = PushStreamOptions;
export type ShareOptions = PushStreamOptions;
export type ShareSyncOptions = {
  __proto__?: null;
  budget?: number;
  backpressure?: BackpressurePolicy;
};
export type DuplexDirectionOptions = ShareSyncOptions;
export type DuplexOptions = PushStreamOptions & {
  a?: DuplexDirectionOptions;
  b?: DuplexDirectionOptions;
};
export type PipeToSyncOptions = {
  __proto__?: null;
  failOnIncompleteClose?: boolean;
  preventClose?: boolean;
  preventFail?: boolean;
};
export type PipeToOptions = WriteOptions & {
  preventClose?: boolean;
  preventFail?: boolean;
};
export type ConsumeSyncOptions = {
  __proto__?: null;
  limit?: number;
};
export type ConsumeOptions = ConsumeSyncOptions & {
  signal?: AbortSignal;
};
export type TextConsumeSyncOptions = ConsumeSyncOptions & {
  encoding?: string;
};
export type TextConsumeOptions = ConsumeOptions & {
  encoding?: string;
};

interface IterConverters {
  __proto__?: null;
  AbortSignal: Converter<AbortSignal>;
  BackpressurePolicy: Converter<BackpressurePolicy>;
  unsignedLongLong: Converter<number>;
  enforceRangeUnsignedLongLong: Converter<number>;
  WriterChunk: Converter<WriterChunk>;
  WriterChunkSequence: SequenceConverter<WriterChunk>;
  WriteOptions: Converter<WriteOptions>;
  PushStreamOptions: Converter<PushStreamOptions>;
  PullOptions: Converter<PullOptions>;
  PipeToOptions: Converter<PipeToOptions>;
  PipeToSyncOptions: Converter<PipeToSyncOptions>;
  ConsumeOptions: Converter<ConsumeOptions>;
  ConsumeSyncOptions: Converter<ConsumeSyncOptions>;
  TextConsumeOptions: Converter<TextConsumeOptions>;
  TextConsumeSyncOptions: Converter<TextConsumeSyncOptions>;
  MergeOptions: Converter<MergeOptions>;
  BroadcastOptions: Converter<BroadcastOptions>;
  ShareOptions: Converter<ShareOptions>;
  ShareSyncOptions: Converter<ShareSyncOptions>;
  DuplexDirectionOptions: Converter<DuplexDirectionOptions>;
  DuplexOptions: Converter<DuplexOptions>;
}

const converters = { __proto__: null } as IterConverters;

function unsignedLongLong(value: unknown, options?: ConversionOptions): number {
  return convertToInt(value, 64, 'unsigned', options);
}

function enforceRangeUnsignedLongLong(value: unknown, options: ConversionOptions = { __proto__: null }): number {
  return convertToInt(value, 64, 'unsigned', {
    __proto__: null,
    prefix: options.prefix,
    context: options.context,
    code: options.code,
    enforceRange: true,
  });
}

function allowStreamBufferOptions(options: ConversionOptions): ConversionOptions {
  return {
    __proto__: null,
    prefix: options.prefix,
    context: options.context,
    code: options.code,
    allowShared: true,
    allowResizable: true,
  };
}

converters.AbortSignal = baseConverters.AbortSignal;
converters.BackpressurePolicy = createEnumConverter('BackpressurePolicy', [
  'strict',
  'unbounded',
  'drop-oldest',
  'drop-newest',
]);
converters.unsignedLongLong = unsignedLongLong;
converters.enforceRangeUnsignedLongLong = enforceRangeUnsignedLongLong;
converters.WriterChunk = (value: unknown, options: ConversionOptions = { __proto__: null }) => {
  if (isUint8Array(value)) {
    return baseConverters.Uint8Array(
      value, allowStreamBufferOptions(options));
  }
  return baseConverters.USVString(value, options);
};
converters.WriterChunkSequence = createSequenceConverter(
  converters.WriterChunk);

const signalMember: DictionaryMember = {
  __proto__: null,
  key: 'signal',
  converter: converters.AbortSignal,
};
const budgetMember: DictionaryMember = {
  __proto__: null,
  key: 'budget',
  converter: converters.unsignedLongLong,
};
const backpressureMember: DictionaryMember = {
  __proto__: null,
  key: 'backpressure',
  converter: converters.BackpressurePolicy,
  defaultValue: () => 'strict',
};
const limitMember: DictionaryMember = {
  __proto__: null,
  key: 'limit',
  converter: converters.enforceRangeUnsignedLongLong,
};

converters.WriteOptions = createDictionaryConverter('WriteOptions', [
  signalMember,
]) as Converter<WriteOptions>;
converters.PushStreamOptions = createDictionaryConverter(
  'PushStreamOptions', [budgetMember, backpressureMember, signalMember]) as Converter<PushStreamOptions>;
converters.PullOptions = createDictionaryConverter('PullOptions', [
  signalMember,
]) as Converter<PullOptions>;
converters.PipeToOptions = createDictionaryConverter('PipeToOptions', [
  {
    __proto__: null,
    key: 'preventClose',
    converter: baseConverters.boolean,
    defaultValue: () => false,
  },
  {
    __proto__: null,
    key: 'preventFail',
    converter: baseConverters.boolean,
    defaultValue: () => false,
  },
  signalMember,
]) as Converter<PipeToOptions>;
converters.PipeToSyncOptions = createDictionaryConverter(
  'PipeToSyncOptions', [
    // Node.js extension.
    {
      __proto__: null,
      key: 'failOnIncompleteClose',
      converter: baseConverters.boolean,
      defaultValue: () => false,
    },
    {
      __proto__: null,
      key: 'preventClose',
      converter: baseConverters.boolean,
      defaultValue: () => false,
    },
    {
      __proto__: null,
      key: 'preventFail',
      converter: baseConverters.boolean,
      defaultValue: () => false,
    },
  ]) as Converter<PipeToSyncOptions>;
converters.ConsumeOptions = createDictionaryConverter('ConsumeOptions', [
  limitMember,
  signalMember,
]) as Converter<ConsumeOptions>;
converters.ConsumeSyncOptions = createDictionaryConverter(
  'ConsumeSyncOptions', [limitMember]) as Converter<ConsumeSyncOptions>;
const encodingMember: DictionaryMember = {
  __proto__: null,
  key: 'encoding',
  converter: baseConverters.DOMString,
  defaultValue: () => 'utf-8',
};
converters.TextConsumeOptions = createDictionaryConverter(
  'TextConsumeOptions', [
    [limitMember, signalMember],
    [encodingMember],
  ]) as Converter<TextConsumeOptions>;
converters.TextConsumeSyncOptions = createDictionaryConverter(
  'TextConsumeSyncOptions', [
    [limitMember],
    [encodingMember],
  ]) as Converter<TextConsumeSyncOptions>;
converters.MergeOptions = createDictionaryConverter('MergeOptions', [
  signalMember,
]) as Converter<MergeOptions>;
converters.BroadcastOptions = createDictionaryConverter(
  'BroadcastOptions', [budgetMember, backpressureMember, signalMember]) as Converter<BroadcastOptions>;
converters.ShareOptions = createDictionaryConverter(
  'ShareOptions', [budgetMember, backpressureMember, signalMember]) as Converter<ShareOptions>;
converters.ShareSyncOptions = createDictionaryConverter(
  'ShareSyncOptions', [budgetMember, backpressureMember]) as Converter<ShareSyncOptions>;
converters.DuplexDirectionOptions = createDictionaryConverter(
  'DuplexDirectionOptions', [
    budgetMember,
    {
      __proto__: null,
      key: 'backpressure',
      converter: converters.BackpressurePolicy,
    },
  ]) as Converter<DuplexDirectionOptions>;
converters.DuplexOptions = createDictionaryConverter('DuplexOptions', [
  {
    __proto__: null,
    key: 'a',
    converter: converters.DuplexDirectionOptions,
  },
  {
    __proto__: null,
    key: 'b',
    converter: converters.DuplexDirectionOptions,
  },
  budgetMember,
  backpressureMember,
  signalMember,
]) as Converter<DuplexOptions>;

export { converters };
