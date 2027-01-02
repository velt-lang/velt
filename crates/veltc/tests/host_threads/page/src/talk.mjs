// The host functions of lib.velt, made on worker 0.
import { Deferred } from "../../velt_web.mjs";

export default function make({ port, running }) {
  let entered = 0;
  let left = false;
  let memory;
  let wait;
  running.then((rt) => {
    memory = rt.memory;
    rt.enter(() => entered++);
    // As a page's module that draws once the program has done its part.
    const enter = rt.enter;
    rt.enter = (f) => {
      enter(f);
      if (rt.depth === 0) left = true;
    };
    // Settling a `Deferred` goes on with the program inside this event.
    port.onmessage = ({ data }) => wait.resolve(data);
    port.start?.();
  });
  return {
    tell: (text) => port.postMessage({ text, shared: !(memory.buffer instanceof ArrayBuffer) }),
    answer() {
      port.postMessage({ ask: true });
      return (wait = new Deferred());
    },
    before: () => entered,
    left: () => left,
  };
}
