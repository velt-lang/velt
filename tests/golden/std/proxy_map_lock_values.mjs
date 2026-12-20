// Node twin of proxy_map_lock_values.velt: a lock in a `shared` cell is a plain cell here.
class Count {
  n = 0;
}

const locks = new Map();

function bump(key) {
  let cell = locks.get(key);
  if (cell === undefined) {
    cell = new Count();
    locks.set(key, cell);
  }
  cell.n += 1;
  return cell.n;
}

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

console.log(counter(1));
console.log(bump("a"), bump("a"), bump("b"));
