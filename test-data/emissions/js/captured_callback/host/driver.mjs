import {create} from "../workdir/out/js/probe.js";
const trace = [];
const open = id => create({
  api: {
    touch() { trace.push(id); return null; },
    decorate(callback) {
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
const saved = a.capture();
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
