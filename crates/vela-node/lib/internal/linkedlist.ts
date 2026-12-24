// Ported from Node.js v26.12.1, lib/internal/linkedlist.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

/** An item of a list, or the list: a ring of both. */
interface Linked {
  _idleNext?: Linked | null;
  _idlePrev?: Linked | null;
}

function init<List extends Linked>(list: List): List {
  list._idleNext = list;
  list._idlePrev = list;
  return list;
}

// Show the most idle item.
function peek(list: Linked): Linked | null {
  if (list._idlePrev === list) return null;
  return list._idlePrev!;
}

// Remove an item from its list.
function remove(item: Linked): void {
  if (item._idleNext) {
    item._idleNext._idlePrev = item._idlePrev;
  }

  if (item._idlePrev) {
    item._idlePrev._idleNext = item._idleNext;
  }

  item._idleNext = null;
  item._idlePrev = null;
}

// Remove an item from its list and place at the end.
function append(list: Linked, item: Linked): void {
  if (item._idleNext || item._idlePrev) {
    remove(item);
  }

  // Items are linked  with _idleNext -> (older) and _idlePrev -> (newer).
  // Note: This linkage (next being older) may seem counter-intuitive at first.
  item._idleNext = list._idleNext;
  item._idlePrev = list;

  // The list _idleNext points to tail (newest) and _idlePrev to head (oldest).
  list._idleNext!._idlePrev = item;
  list._idleNext = item;
}

function isEmpty(list: Linked): boolean {
  return list._idleNext === list;
}

export { init, peek, remove, append, isEmpty };
export type { Linked };
