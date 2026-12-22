// Sloppy object-literal methods: a failed `super` Set is silent, a null home
// prototype still throws.
const out = [];
const t = (n, f) => {
  try {
    out.push(n + ' ' + f());
  } catch (e) {
    out.push(n + ' ! ' + e.name + ' ' + e.message);
  }
};

{
  const proto = {};
  Object.defineProperty(proto, 'ro', { value: 1, writable: false });
  const o = {
    write() {
      super.ro = 2;
      return 'silent ' + this.ro;
    },
  };
  Object.setPrototypeOf(o, proto);
  t('readonly', () => o.write());
}

{
  const o = {
    write() {
      Object.freeze(this);
      super.x = 1;
      return 'frozen ' + this.x;
    },
  };
  t('frozen', () => o.write());
}

{
  const o = {
    write() {
      super.x = 1;
      return 'prim ' + typeof this;
    },
  };
  t('primitive', () => o.write.call(1));
}

{
  const o = {
    write(k) {
      super[k] = 1;
      return 'wrote';
    },
    read(k) {
      return super[k];
    },
  };
  Object.setPrototypeOf(o, null);
  const key = {
    toString() {
      out.push('null toString');
      return 'k';
    },
  };
  t('null write', () => o.write('k'));
  t('null write key', () => o.write(key));
  t('null read key', () => o.read(key));
}

{
  class C {
    write() {
      Object.freeze(this);
      super.x = 1;
    }
  }
  t('class strict', () => new C().write());
}

module.exports = out.join('\n');
