function run(kind) {
  const events = [];
  const it = {
    get [Symbol.iterator]() {
      events.push('iterator');
      return function () {
        let index = 0;
        return {
          get next() {
            events.push('next');
            return function () {
              const i = index++;
              events.push('step'+i);
              if (kind === 'throw' && i) throw Error('step');
              return {get done(){events.push('done');return kind === 'short' && i === 1;},
                      get value(){events.push('value');return i ? undefined : 1;}};
            };
          },
          get return() {
            events.push('return');
            if (kind === 'getter') throw Error('close');
            return () => {events.push('closed');return kind === 'bad' ? 1 : {};};
          }
        }
      };
    }
  };
  try {
    const [a,b=2] = new Proxy(it,{});
    events.push(a,b);
  } catch(e) { events.push(e.name); }
  try { for (const x of it) { throw Error('body'); } } catch (e) { events.push(e.message); }
  console.log(kind,events.join());
}
for (const kind of ['normal','short','throw','getter','bad']) run(kind);
const s = new Set([1,2]);
s[Symbol.iterator] = function*(){yield 7;};
const [a,b=8] = s;
console.log(a,b);
