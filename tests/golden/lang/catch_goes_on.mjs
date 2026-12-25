// check: no leaks
// A `catch` that uses its variable takes a `TypeError` of Velt's own checks (a member of `null`
// through `any`, a conversion that doesn't fit) however it goes on: `continue`, `break`, `return`
// or a loop of its own (#5742).
class App extends Error {
  code = 7;
}

function lines(zs) {
  let out = "";
  for (const z of zs) {
    try {
      out += z.q;
    } catch (e) {
      out += (e).message;
      continue;
    }
    out += ";";
  }
  return out;
}

function until(zs) {
  let out = "";
  for (const z of zs) {
    try {
      out += z.q;
    } catch (e) {
      out += (e).name;
      break;
    }
    out += ";";
  }
  return out;
}

// Labels, a loop in the `catch` with a `break` of its own, and what the round holds.
function labelled(zs) {
  let out = "";
  outer: for (let i = 0; i < 3; i++) {
    for (const z of zs) {
      const held = "h" + i;
      try {
        out += z.q + held;
      } catch (e) {
        for (const c of (e).message) {
          if (c === "r") {
            out += c;
            break;
          }
        }
        if (i === 1) continue outer;
        if (i === 2) break outer;
        continue;
      }
      out += ",";
    }
    out += ";";
  }
  return out;
}

function retries(z) {
  let i = 0;
  while (true) {
    i++;
    try {
      z.f.g = i;
      if (i > 3) return i;
    } catch (e) {
      if (i > 2) return -(e).message.length;
      continue;
    }
  }
}

function doWhile(zs) {
  let i = 0;
  let s = "";
  do {
    try {
      s += zs[i].q;
    } catch (e) {
      s += (e).name.length;
      continue;
    }
    s += ".";
  } while (++i < zs.length);
  return s;
}

function switched(z, k) {
  let r = "";
  switch (k) {
    case "a":
      try {
        r += z.q;
      } catch (e) {
        r += (e).name;
        break;
      }
      r += "!";
      break;
    default:
      r = "d";
  }
  return r + k;
}

// With an error of its own in the `try` too.
function mixed(zs) {
  let s = "";
  for (let i = 0; i < zs.length; i++) {
    try {
      if (i === 2) throw new App("app");
      s += zs[i].q;
    } catch (e) {
      if (e instanceof App) {
        s += e.code;
        continue;
      }
      s += (e).name;
      if (i > 3) break;
      continue;
    }
    s += ",";
  }
  return s;
}

// A closure that writes a variable of the function around it.
function each(zs) {
  let s = "";
  zs.forEach((z) => {
    try {
      s += z.q;
    } catch (e) {
      s += (e).name;
    }
    s += ",";
  });
  return s;
}

// Result types inferred from the `return`s.
const inferred = (z) => {
  try {
    return z.q;
  } catch (e) {
    console.log((e).message);
    return -1;
  }
};

const zs = [{ q: 1 }, null, { q: 2 }];
console.log(lines(zs), until(zs), labelled(zs));
console.log(retries({ f: { g: 0 } }), retries(null), doWhile(zs));
console.log(switched({ q: 1 }, "a"), switched(null, "a"), switched(null, "b"));
console.log(mixed([{ q: 1 }, null, null, { q: 3 }, undefined, { q: 5 }]), each(zs));
console.log(inferred({ q: 1 }), inferred(null));
console.log(
  zs.map((x) => {
    try {
      return x.q.toFixed(1);
    } catch (e) {
      return (e).message;
    }
  }).join("|"),
);
