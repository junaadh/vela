// Ported from Node.js v26.12.1, lib/internal/webstreams/util.js (MIT: see crates/vela-node/LICENSE).
// The symbols and Queue are what `--expose-internals` tests read. Stream classes
// in `stream/web` store their controller under `kState`.

export const kState: unique symbol = Symbol('kState') as typeof kState;
export const kType: unique symbol = Symbol('kType') as typeof kType;

export class Queue {
  head = 0;
  tail = 0;
  length = 0;
  capacityMask: number;
  list: unknown[];
  dequeuedSize = 0;

  constructor(listLength = 8) {
    this.capacityMask = listLength - 1;
    this.list = new Array(listLength);
  }

  push(entry: unknown): void {
    if (this.length === this.list.length) this.grow();
    const tail = this.tail;
    this.list[tail] = entry;
    this.tail = (tail + 1) & this.capacityMask;
    this.length++;
  }

  shift(): unknown {
    const head = this.head;
    const list = this.list;
    const entry = list[head];
    list[head] = undefined;
    this.head = (head + 1) & this.capacityMask;
    if (--this.length === 0) this.rewind();
    return entry;
  }

  peek(): unknown {
    return this.list[this.head];
  }

  pushPair(value: unknown, size: unknown): void {
    if (this.length * 2 === this.list.length) this.grow();
    const tail = this.tail;
    const list = this.list;
    list[tail] = value;
    list[tail + 1] = size;
    this.tail = (tail + 2) & this.capacityMask;
    this.length++;
  }

  shiftPair(): unknown {
    const head = this.head;
    const list = this.list;
    const value = list[head];
    this.dequeuedSize = list[head + 1] as number;
    list[head] = undefined;
    list[head + 1] = undefined;
    this.head = (head + 2) & this.capacityMask;
    if (--this.length === 0) this.rewind();
    return value;
  }

  peekPairValue(): unknown {
    return this.list[this.head];
  }

  grow(): void {
    const list = this.list;
    const capacity = list.length;
    const head = this.head;
    if (head !== 0) {
      const relinearized = new Array(capacity * 2);
      let n = 0;
      for (let i = head; i < capacity; i++) relinearized[n++] = list[i];
      for (let i = 0; i < head; i++) relinearized[n++] = list[i];
      this.list = relinearized;
      this.head = 0;
    } else {
      list.length = capacity * 2;
    }
    this.tail = capacity;
    this.capacityMask = (capacity * 2) - 1;
  }

  rewind(): void {
    this.head = 0;
    this.tail = 0;
    if (this.list.length > 1024) {
      this.list.length = 8;
      this.capacityMask = 0b111;
    }
  }
}

const utilExports = {
  kState,
  kType,
  Queue,
};

export { utilExports as 'module.exports' };
export default utilExports;
