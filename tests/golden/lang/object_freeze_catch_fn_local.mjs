// The Node twin of tests/golden/lang/object_freeze_catch_fn_local.velt; its .out is what Node 22
// prints.
function make(v) {
  const cell = { value: v };
  return Object.freeze(cell);
}

const fns = [];
const owner = {
  onUnmounted(fn) {
    fns.push(fn);
  },
};

function onUnmounted(fn) {
  owner.onUnmounted(fn);
}

const hooks = new Set();
function keep(instance) {
  const dispose = instance?.dispose;
  if (typeof dispose === "function") {
    hooks.add(dispose);
  }
}

const handlers = new Set();
function onCreated(handler) {
  handlers.add(handler);
  const unsubscribe = () => {
    handlers.delete(handler);
  };
  try {
    onUnmounted(unsubscribe);
  } catch {
    console.log("caught");
  }
}

function poke(c) {
  try {
    c.value = 5;
  } catch (e) {
    console.log("poke threw", e instanceof TypeError);
  }
}

const stored = (n) => console.log("stored", n);
keep({ dispose: stored });
onCreated((t) => console.log(t));
console.log(handlers.size, fns.length, hooks.size);
for (const f of fns) f({ n: 1 });
console.log(handlers.size);
poke(make(3));
