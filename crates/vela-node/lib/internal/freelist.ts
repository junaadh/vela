// Ported from Node.js v26.12.1, lib/internal/freelist.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

class FreeList<T> {
  name: string;
  ctor: () => T;
  max: number;
  list: T[];

  constructor(name: string, max: number, ctor: () => T) {
    this.name = name;
    this.ctor = ctor;
    this.max = max;
    this.list = [];
  }

  alloc(): T {
    // Vela: no list passes arguments to its constructor.
    return this.list.length > 0 ?
      this.list.pop() as T :
      this.ctor();
  }

  free(obj: T): boolean {
    if (this.list.length < this.max) {
      this.list.push(obj);
      return true;
    }
    return false;
  }
}

export default FreeList;
export { FreeList as 'module.exports' };
