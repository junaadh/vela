// Node's `node:constants`: merges os, fs, and crypto constants (lib/constants.js).

import os from 'node:os';
import fs from 'node:fs';
import { constants as cryptoConstants } from 'node:crypto';

const { ObjectAssign, ObjectFreeze } = primordials;

const constants: Record<string, unknown> = {};
ObjectAssign(constants, os.constants.dlopen);
ObjectAssign(constants, os.constants.errno);
ObjectAssign(constants, os.constants.priority);
ObjectAssign(constants, os.constants.signals);
ObjectAssign(constants, fs.constants);
ObjectAssign(constants, cryptoConstants);
ObjectFreeze(constants);

export default constants;
export { constants as 'module.exports' };
