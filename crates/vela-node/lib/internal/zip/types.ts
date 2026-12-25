// Vela's own: the shapes the ZIP modules pass between them. Types only.

export interface ZipOptions {
  comment?: string | Uint8Array;
  mode?: number;
  modified?: Date;
  method?: 'deflate' | 'store' | 'zstd';
  symlink?: boolean;
  followSymlinks?: boolean;
  maxSize?: number;
  verify?: boolean;
  writable?: boolean;
  baseOffset?: number;
  __proto__?: null;
}

/** What an entry that is written again, or was made here, is serialized from. */
export interface EntryMeta {
  name: Buffer;
  comment: Buffer;
  extra: Buffer;
  flags: number;
  method: number;
  crc: number;
  compressedSize: number;
  uncompressedSize: number;
  modified: Date;
  extendedMtime: number | null;
  external: number;
  internal: number;
  madeBy: number;
  pending: boolean;
}

export interface MemberInfo {
  name: string;
  flags: number;
  method: number;
  crc32: number;
  uncompressedSize: number;
}

/** The descriptor a `ZipFile` shares with its entries. */
export interface FileHandle {
  fd: number;
  closed: boolean;
  closing: boolean;
  reads: number;
  drain: (() => void) | null;
}

export interface ArchiveEnd {
  totalRecords: number;
  centralDirectoryOffset: number;
  centralDirectorySize: number;
  comment: Buffer;
  prefix: number;
  needTailFrom?: undefined;
}

/** The end of an archive lies further back than the bytes at hand. */
export interface NeedTail {
  needTailFrom: number;
}

export type Callback<T = void> = (err: Error | null, result: T) => void;
