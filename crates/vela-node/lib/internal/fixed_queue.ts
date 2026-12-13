// Ported from Node.js v26.12.1, lib/internal/fixed_queue.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types and an ES module export in place of
// `module.exports`.

const {
  Array,
  ArrayPrototypeFill,
} = primordials;

// Currently optimal queue size, tested on V8 6.0 - 6.6. Must be power of two.
const kSize = 2048;
const kMask = kSize - 1;

// The FixedQueue is implemented as a singly-linked list of fixed-size
// circular buffers. It looks something like this:
//
//  head                                                       tail
//    |                                                          |
//    v                                                          v
// +-----------+ <-----\       +-----------+ <------\         +-----------+
// |  [null]   |        \----- |   next    |         \------- |   next    |
// +-----------+               +-----------+                  +-----------+
// |   item    | <-- bottom    |   item    | <-- bottom       | undefined |
// |   item    |               |   item    |                  | undefined |
// |   item    |               |   item    |                  | undefined |
// |   item    |               |   item    |                  | undefined |
// |   item    |               |   item    |       bottom --> |   item    |
// |   item    |               |   item    |                  |   item    |
// |    ...    |               |    ...    |                  |    ...    |
// |   item    |               |   item    |                  |   item    |
// |   item    |               |   item    |                  |   item    |
// | undefined | <-- top       |   item    |                  |   item    |
// | undefined |               |   item    |                  |   item    |
// | undefined |               | undefined | <-- top  top --> | undefined |
// +-----------+               +-----------+                  +-----------+
//
// Or, if there is only one circular buffer, it looks something
// like either of these:
//
//  head   tail                                 head   tail
//    |     |                                     |     |
//    v     v                                     v     v
// +-----------+                               +-----------+
// |  [null]   |                               |  [null]   |
// +-----------+                               +-----------+
// | undefined |                               |   item    |
// | undefined |                               |   item    |
// |   item    | <-- bottom            top --> | undefined |
// |   item    |                               | undefined |
// | undefined | <-- top            bottom --> |   item    |
// | undefined |                               |   item    |
// +-----------+                               +-----------+
//
// Adding a value means moving `top` forward by one, removing means
// moving `bottom` forward by one. After reaching the end, the queue
// wraps around.
//
// When `top === bottom` the current queue is empty and when
// `top + 1 === bottom` it's full. This wastes a single space of storage
// but allows much quicker checks.

class FixedCircularBuffer<T> {
  bottom: number;
  top: number;
  list: (T | undefined)[];
  next: FixedCircularBuffer<T> | null;

  constructor() {
    this.bottom = 0;
    this.top = 0;
    this.list = ArrayPrototypeFill(new Array<T | undefined>(kSize), undefined);
    this.next = null;
  }

  isEmpty(): boolean {
    return this.top === this.bottom;
  }

  isFull(): boolean {
    return ((this.top + 1) & kMask) === this.bottom;
  }

  push(data: T): void {
    this.list[this.top] = data;
    this.top = (this.top + 1) & kMask;
  }

  shift(): T | null {
    const nextItem = this.list[this.bottom];
    if (nextItem === undefined)
      return null;
    this.list[this.bottom] = undefined;
    this.bottom = (this.bottom + 1) & kMask;
    return nextItem;
  }
}

class FixedQueue<T> {
  static #pool: FixedCircularBuffer<unknown>[] = [];

  head: FixedCircularBuffer<T>;
  tail: FixedCircularBuffer<T>;

  constructor() {
    this.head = this.tail = FixedQueue.#reuse<T>() ?? new FixedCircularBuffer<T>();
  }

  // Vela: one pool serves every queue, whatever it holds, as in Node; a pooled buffer is
  // empty, so it holds no value of any other type.
  static #reuse<T>(): FixedCircularBuffer<T> | undefined {
    return FixedQueue.#pool.pop() as FixedCircularBuffer<T> | undefined;
  }

  isEmpty(): boolean {
    return this.head.isEmpty();
  }

  push(data: T): void {
    if (this.head.isFull()) {
      // Head is full: Creates a new queue, sets the old queue's `.next` to it,
      // and sets it as the new main queue.
      this.head = this.head.next = FixedQueue.#reuse<T>() ?? new FixedCircularBuffer<T>();
    }
    this.head.push(data);
  }

  shift(): T | null {
    const tail = this.tail;
    const next = tail.shift();
    if (tail.isEmpty() && tail.next !== null) {
      // If there is another queue, it forms the new tail.
      this.tail = tail.next;
      tail.next = null;
      tail.bottom = 0;
      tail.top = 0;

      if (FixedQueue.#pool.length < 64) {
        FixedQueue.#pool.push(tail); // Recycle old tail
      }
    }
    return next;
  }
}

export default FixedQueue;
export { FixedQueue as 'module.exports' };
