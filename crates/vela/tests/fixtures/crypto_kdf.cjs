const crypto = require('crypto');

const show = (label, f) => {
  try {
    const value = f();
    console.log(label, Buffer.from(value).toString('hex'));
  } catch (error) {
    console.log(label, error.name, error.code ?? '', error.message);
  }
};

show('pbkdf2', () => crypto.pbkdf2Sync('password', 'salt', 2, 20, 'sha1'));
show('pbkdf2 views', () => crypto.pbkdf2Sync(new DataView(new ArrayBuffer(4)), new Uint16Array(2), 1, 16, 'sha256'));
show('pbkdf2 no digest', () => crypto.pbkdf2('p', 's', 1, 8, () => {}));
show('pbkdf2 callback as digest', () => crypto.pbkdf2('p', 's', 1, 8, function named() {}));
show('pbkdf2 digest first', () => crypto.pbkdf2Sync(1, 's', 1, 8, 2));
show('pbkdf2 unknown', () => crypto.pbkdf2Sync('p', 's', 1, 8, 'md55'));
show('pbkdf2 password', () => crypto.pbkdf2Sync(1, 's', 1, 8, 'sha1'));
show('pbkdf2 iterations', () => crypto.pbkdf2Sync('p', 's', 0, 8, 'sha1'));

show('hkdf', () => crypto.hkdfSync('sha256', 'key', 'salt', 'info', 20));
show('hkdf key object', () => crypto.hkdfSync('sha1', crypto.createSecretKey(Buffer.from('key')), '', '', 10));
show('hkdf salt', () => crypto.hkdfSync('sha256', 'key', 1, 'info', 20));
show('hkdf length', () => crypto.hkdfSync('sha256', 'key', 'salt', 'info', 'x'));
show('hkdf info', () => crypto.hkdfSync('sha256', 'key', 'salt', Buffer.alloc(1025), 20));
show('hkdf unknown', () => crypto.hkdfSync('nope', 'key', 'salt', 'info', 20));
show('hkdf too long', () => crypto.hkdfSync('sha512', 'key', '', '', 64 * 255 + 1));

crypto.pbkdf2('password', 'salt', 2, 20, 'sha512', (error, key) => {
  show('pbkdf2 later', () => key);
  crypto.hkdf('sha384', 'key', 'salt', 'info', 16, (failed, bits) => show('hkdf later', () => bits));
});
