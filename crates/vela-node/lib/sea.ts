// Ported from Node.js v26.12.1, lib/sea.js (MIT: see crates/vela-node/LICENSE).

import * as sea from 'node:internal/sea';

const { isSea, getAsset, getRawAsset, getAssetAsBlob, getAssetKeys } = sea;
const exported = { isSea, getAsset, getRawAsset, getAssetAsBlob, getAssetKeys };

export { isSea, getAsset, getRawAsset, getAssetAsBlob, getAssetKeys };
export { exported as 'module.exports' };
export default exported;
