// Node twin of handler_reactive_map_any_identity.velt (node:http in place of `serve`).
import http from "node:http";

const seen = [];

function remember(v) {
  for (let i = 0; i < seen.length; i++) {
    if (seen[i] === v) return i;
  }
  seen.push(v);
  return seen.length - 1;
}

function reactive(target) {
  return new Proxy(target, {
    get(t, key, receiver) {
      return Reflect.get(t, key, receiver);
    },
  });
}

function counter(start) {
  const state = reactive({ count: start });
  const tags = reactive(new Map());
  const a = remember(state);
  const b = remember(state);
  return `<button>${state.count} ${a} ${b} ${remember(tags)} ${JSON.stringify(state)}</button>`;
}

const server = http.createServer((req, res) => res.end(counter(1)));
server.listen(0, async () => {
  const res = await fetch(`http://127.0.0.1:${server.address().port}/`);
  console.log(await res.text());
  server.close();
});
