// `vela:sea`: the application this executable is, if `vela compile` or `--build-sea` made it one.

import { embeddedRoot } from 'vela:node/sea';
import * as sea from 'node:internal/sea';

const { isSea, getAsset, getRawAsset, getAssetAsBlob, getAssetKeys } = sea;
/** The folder of the application's files, which `node:fs` reads as any others; else `undefined`. */
const root: string | undefined = embeddedRoot();
const exported = { isSea, getAsset, getRawAsset, getAssetAsBlob, getAssetKeys, root };

export { isSea, getAsset, getRawAsset, getAssetAsBlob, getAssetKeys, root };
export { exported as 'module.exports' };
export default exported;
