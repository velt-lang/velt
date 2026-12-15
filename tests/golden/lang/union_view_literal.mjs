function useAction(f) {
  const s = { st: "idle", data: null, has: false, err: null };
  const run = async (n) => {
    s.st = "pending";
    const r = f(n);
    s.st = "ready";
    s.data = r;
    s.has = true;
    return r;
  };
  const reset = () => {
    s.st = "idle";
    s.data = null;
    s.has = false;
  };
  const action = {
    get state() {
      return s.st;
    },
    get value() {
      return s.data;
    },
    get hasValue() {
      return s.has;
    },
    get error() {
      return s.err;
    },
    get loading() {
      return s.st === "pending";
    },
    match(arms) {
      if (s.st === "ready" && arms.ready && s.data !== null) return arms.ready(s.data);
      if (s.st === "idle" && arms.idle) return arms.idle();
      return undefined;
    },
    run,
    reset,
  };
  return action;
}

async function main() {
  const a = useAction((n) => n * 2);
  console.log(a.state, a.loading);
  await a.run(4);
  switch (a.state) {
    case "ready":
      console.log("ready", a.value + 1);
      break;
    default:
      console.log("other");
  }
  console.log(a.match({ ready: (v) => `got ${v}`, idle: () => "none" }));
  a.reset();
  console.log(a.state, a.hasValue, a.match({ ready: (v) => `got ${v}`, idle: () => "none" }));
}

main();
