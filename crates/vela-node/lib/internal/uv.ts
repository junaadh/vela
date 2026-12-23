// The error numbers of Node's `internalBinding('uv')` that the ported modules compare with.
// libuv's are the system's own, negated, or its own where the system has none.

const isDarwin = process.platform === 'darwin';

const UV_EBADF = -9;
const UV_EINVAL = -22;
const UV_EPIPE = -32;
const UV_EADDRINUSE = isDarwin ? -48 : -98;
const UV_ENOBUFS = isDarwin ? -55 : -105;
const UV_ENOTCONN = isDarwin ? -57 : -107;
const UV_ETIMEDOUT = isDarwin ? -60 : -110;
const UV_ECANCELED = isDarwin ? -89 : -125;
const UV_EPROTO = isDarwin ? -100 : -71;
const UV_EOF = -4095;

export {
  UV_EBADF,
  UV_EINVAL,
  UV_EPIPE,
  UV_EADDRINUSE,
  UV_ENOBUFS,
  UV_ENOTCONN,
  UV_ETIMEDOUT,
  UV_ECANCELED,
  UV_EPROTO,
  UV_EOF,
};
