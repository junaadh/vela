// The error numbers of Node's `internalBinding('uv')` that the ported modules compare with.
// libuv's are the system's own, negated, or its own where the system has none.

const isDarwin = process.platform === 'darwin';

const UV_ENOENT = -2;
const UV_ESRCH = -3;
const UV_EBADF = -9;
const UV_EACCES = -13;
const UV_EINVAL = -22;
const UV_ENFILE = -23;
const UV_EMFILE = -24;
const UV_EPIPE = -32;
const UV_EAGAIN = isDarwin ? -35 : -11;
const UV_ENOSYS = isDarwin ? -78 : -38;
const UV_EADDRINUSE = isDarwin ? -48 : -98;
const UV_ENOBUFS = isDarwin ? -55 : -105;
const UV_ENOTCONN = isDarwin ? -57 : -107;
const UV_ETIMEDOUT = isDarwin ? -60 : -110;
const UV_ECANCELED = isDarwin ? -89 : -125;
const UV_EPROTO = isDarwin ? -100 : -71;
const UV_EOF = -4095;
const UV_EBUSY = -16;
const UV_EEXIST = -17;
const UV_EXDEV = -18;
const UV_ENOTDIR = -20;
const UV_EISDIR = -21;
const UV_EROFS = -30;
const UV_ENOTEMPTY = isDarwin ? -66 : -39;
const UV_ELOOP = isDarwin ? -62 : -40;

export {
  UV_EBUSY,
  UV_EEXIST,
  UV_EXDEV,
  UV_ENOTDIR,
  UV_EISDIR,
  UV_EROFS,
  UV_ENOTEMPTY,
  UV_ELOOP,
  UV_ENOENT,
  UV_ESRCH,
  UV_EACCES,
  UV_ENFILE,
  UV_EMFILE,
  UV_EAGAIN,
  UV_ENOSYS,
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
