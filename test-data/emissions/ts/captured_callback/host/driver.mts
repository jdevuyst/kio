import {create} from "../workdir/out/ts/probe.js";
const trace: string[] = [];
const open = (id: string) => create({
  api: {
    touch() { trace.push(id); return null; },
    decorate<T>(callback: (value: T) => T): (value: T) => T {
      trace.push(id);
      return value => {
        trace.push("(");
        const result = callback(value);
        trace.push(")");
        return result;
      };
    },
  },
}).api;
const a = open("A");
const saved: (value: null) => null = a.capture();
const b = open("B");
b.deliver(saved);
a.deliver(b.capture());
b.deliver(saved);
const chain = b.relay(saved);
const c = open("C");
c.deliver(chain);
a.deliver(chain);
b.deliver(c.relay(a.relay(chain)));
b.resume(saved);
console.log(trace.join(""));
