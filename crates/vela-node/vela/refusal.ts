const { Error } = primordials;

import { enabled } from 'vela:node/permission';

const permissionEnabled: boolean = enabled();

/** The permission model's error: ERR_ACCESS_DENIED. */
export type Refusal = Error & { code: string };

function isRefusal(error: unknown): error is Refusal {
  return permissionEnabled && error instanceof Error && 'code' in error && error.code === 'ERR_ACCESS_DENIED';
}

/**
 * The error the permission model refused a host call with, for a call that hands it to its caller
 * in place of an errno, as some of Node's C++ does. Anything else that was thrown goes on.
 */
export function refusal(error: unknown): Refusal {
  if (!isRefusal(error)) throw error;
  return error;
}
