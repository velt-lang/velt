// An array that is a view of a proxy, in functions without a handler: an error of the proxy's trap comes out of each
// thing they do with it: one element read, the length, the array as a whole and the array written back. The
// caller has it, also through std's functions with a callback, and a program goes on after it.

let refuses = "";

function guarded(xs) {
  return new Proxy(xs, {
    get(target, key) {
      if (refuses === `get ${String(key)}`) {
        throw new RangeError(`no read of ${String(key)}`);
      }
      return target[key];
    },
    set(target, key, value) {
      if (refuses === `set ${String(key)}`) {
        throw new RangeError(`no write of ${String(key)}`);
      }
      target[key] = value;
      return true;
    },
  });
}

function tried(name, what, f) {
  refuses = what;
  try {
    const got = f();
    refuses = "";
    console.log(`${name}: ${String(got)}`);
  } catch (e) {
    refuses = "";
    console.log(`${name}: ${(e).name}: ${(e).message}`);
  }
}

// One element.
function at(xs, i) {
  return xs[i] + 1;
}
function squares(xs, i) {
  return xs[i] * xs[i] + xs[i + 1] * xs[i + 1];
}
function sum(xs) {
  let s = 0;
  for (let i = 0; i < 3; i++) {
    s += xs[i];
  }
  return s;
}
// The length.
function size(xs) {
  return xs.length * 2;
}
function counted(xs) {
  let n = 0;
  for (let i = 0; i < xs.length; i++) {
    n++;
  }
  return n;
}
// The whole array, and the array written back.
function text(xs) {
  return `<${xs.join("-")}>`;
}
function part(xs) {
  return xs.slice(1).join();
}
function down(xs) {
  xs.sort((a, b) => b - a);
  return "sorted";
}
function filled(xs) {
  xs.fill(7);
  return "filled";
}
function turned(xs) {
  xs.reverse();
  return "turned";
}

function all(name, make) {
  for (const what of ["", "get 1", "get 2", "get length", "set 0", "set 2"]) {
    const says = `${name}, ${what === "" ? "nothing refused" : what}`;
    if (what !== "get length") {
      tried(`${says}: at`, what, () => at(make(), 1));
      tried(`${says}: squares`, what, () => squares(make(), 1));
      tried(`${says}: sum`, what, () => sum(make()));
    }
    tried(`${says}: size`, what, () => size(make()));
    tried(`${says}: counted`, what, () => counted(make()));
    tried(`${says}: join`, what, () => text(make()));
    tried(`${says}: slice`, what, () => part(make()));
    tried(`${says}: sort`, what, () => down(make()));
    tried(`${says}: fill`, what, () => filled(make()));
    tried(`${says}: reverse`, what, () => turned(make()));
    tried(`${says}: map`, what, () => make().map((x) => x * 2).join());
    tried(`${says}: filter`, what, () => make().filter((x) => x > 1).length);
    tried(`${says}: reduce`, what, () => make().reduce((a, b) => a + b, 0));
    tried(`${says}: some`, what, () => make().some((x) => x === 9));
    tried(`${says}: find`, what, () => make().find((x) => x === 3));
    tried(`${says}: forEach`, what, () => {
      let n = 0;
      make().forEach((x) => {
        n += x;
      });
      return n;
    });
    tried(`${says}: indexOf`, what, () => make().indexOf(3));
    tried(`${says}: spread`, what, () => [...make()].length);
  }
}

all("plain", () => [1, 3, 2]);
all("view", () => guarded([1, 3, 2]));
