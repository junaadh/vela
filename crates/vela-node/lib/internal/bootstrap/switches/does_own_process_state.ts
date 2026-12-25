// Ported from Node.js v26.12.1, lib/internal/bootstrap/switches/does_own_process_state.js
// (MIT: see crates/vela-node/LICENSE): the setters of the process's ids, with what
// src/node_credentials.cc does for them. The rest of the file is in bootstrap/node.ts.

import { codes, systemError } from 'node:internal/errors';
import { validateArray, validateUint32 } from 'node:internal/validators';
import {
  groupId,
  initgroups as hostInitgroups,
  setCredential,
  setgroups as hostSetgroups,
  userId,
  userName,
} from 'vela:node/process';

const { ERR_INVALID_ARG_TYPE, ERR_UNKNOWN_CREDENTIAL } = codes;
const { ArrayPrototypePush } = primordials;

type Id = string | number;

/** Which id `setCredential` sets, as src/lib.rs numbers them. */
const kUser = 0;
const kEffectiveUser = 1;
const kGroup = 2;
const kEffectiveGroup = 3;

function throwIfFailed({ 0: errno, 1: text }: [errno: number, text: string], syscall: string): void {
  if (errno !== 0) throw systemError(errno, text, syscall);
}

/** The number of a group given by name or number, -1 for a name no group has. */
function gidOf(group: Id): number {
  return typeof group === 'number' ? group : groupId(group);
}

function initgroups(user: Id, extraGroup: Id): void {
  validateId(user, 'user');
  validateId(extraGroup, 'extraGroup');
  const name = typeof user === 'number' ? userName(user) : user;
  if (name === undefined) throw new ERR_UNKNOWN_CREDENTIAL('User', user);
  const group = gidOf(extraGroup);
  if (group === -1) throw new ERR_UNKNOWN_CREDENTIAL('Group', extraGroup);
  throwIfFailed(hostInitgroups(name, group), 'initgroups');
}

function setgroups(groups: Id[]): void {
  validateArray(groups, 'groups');
  for (let i = 0; i < groups.length; i++) {
    validateId(groups[i], `groups[${i}]`);
  }
  const ids: number[] = [];
  for (let i = 0; i < groups.length; i++) {
    const id = gidOf(groups[i]);
    if (id === -1) throw new ERR_UNKNOWN_CREDENTIAL('Group', groups[i]);
    ArrayPrototypePush(ids, id);
  }
  throwIfFailed(hostSetgroups(ids), 'setgroups');
}

function wrapIdSetter(type: 'User' | 'Group', kind: number, syscall: string): (id: Id) => void {
  return function(id) {
    validateId(id, 'id');
    const number = typeof id === 'number' ? id >>> 0 : type === 'User' ? userId(id) : groupId(id);
    if (number === -1) throw new ERR_UNKNOWN_CREDENTIAL(type, id);
    throwIfFailed(setCredential(kind, number), syscall);
  };
}

function validateId(id: unknown, name: string): void {
  if (typeof id === 'number') {
    validateUint32(id, name);
  } else if (typeof id !== 'string') {
    throw new ERR_INVALID_ARG_TYPE(name, ['number', 'string'], id);
  }
}

export const credentialSetters = {
  initgroups,
  setgroups,
  setegid: wrapIdSetter('Group', kEffectiveGroup, 'setegid'),
  seteuid: wrapIdSetter('User', kEffectiveUser, 'seteuid'),
  setgid: wrapIdSetter('Group', kGroup, 'setgid'),
  setuid: wrapIdSetter('User', kUser, 'setuid'),
};
