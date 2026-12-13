// `experimentalDecorators`: TypeScript's older decorators, as tsc lowers them.
const out: string[] = [];
function log(target: any, key: string, desc: PropertyDescriptor) {
  const f = desc.value;
  desc.value = function (this: unknown, ...a: any[]) { out.push("call " + key); return f.apply(this, a); };
  return desc;
}
function tag(cls: Function) { (cls as any).tagged = true; }
function prop(target: any, key: string) { out.push("prop " + key + " " + typeof target); }
@tag class S { @prop x = 1; @log hi(n: number) { return n + this.x; } }
out.push(String(new S().hi(2)), String((S as any).tagged));
out.join(" | ");
