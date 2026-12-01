// Node twin of map_set_iterator_helpers.velt.
// ES2025's iterator helpers on a `Map`'s and a `Set`'s iterators, as Node 22 runs them (#3842):
// laziness and the order of side effects, the callbacks' positions, where `some`, `every` and
// `find` stop, closing a helper they read, the counts of `take` and `drop`, callbacks that throw,
// `reduce` without a start, helpers in joins, spreads and through `any`, and joins that stay live.

function show(r) {
  if (r.done) {
    return "done";
  }
  return `${r.value}`;
}

function order() {
  const m = new Map([
    ["a", 1],
    ["b", 2],
    ["c", 3],
    ["d", 4],
  ]);
  const log = [];
  const h = m
    .values()
    .map((v, i) => {
      log.push(`map ${v}@${i}`);
      return v * 10;
    })
    .filter((v, i) => {
      log.push(`filter ${v}@${i}`);
      return v != 20;
    });
  log.push("made");
  log.push(`next ${show(h.next())}`);
  log.push(`next ${show(h.next())}`);
  const t = m
    .values()
    .take(3)
    .drop(1)
    .map((v, i) => {
      log.push(`late ${v}@${i}`);
      return v;
    });
  log.push("chained");
  log.push(`rest ${[...t].join(",")}`);
  const fm = m.keys().flatMap((k, i) => [k, `${k}${i}`]);
  log.push(`flatMap ${[...fm].join(",")}`);
  m.values().forEach((v, i) => {
    log.push(`each ${v}@${i}`);
  });
  console.log(log.join("\n"));
  console.log(String(h), `${h}`, h.toString());
}

function stops() {
  const s = new Set([1, 2, 3, 4, 5]);
  let calls = 0;
  const some = s.values().some((v, i) => {
    calls++;
    return v == 2 && i == 1;
  });
  console.log("some", some, calls);
  calls = 0;
  const every = s.values().every((v) => {
    calls++;
    return v < 3;
  });
  console.log("every", every, calls);
  calls = 0;
  const found = s.values().find((v) => {
    calls++;
    return v > 3;
  });
  const none = s.values().find((v) => v > 9);
  console.log("find", found, calls, none);
  const idx = [];
  const kept = s.values().filter((v, i) => {
    idx.push(`${v}@${i}`);
    return v % 2 == 1;
  });
  console.log("filter", [...kept].join(","), idx.join(" "));
  // A map's iterator has no `return()`: what `some` left stays.
  const it = s.values();
  console.log(it.some((v) => v == 2), [...it].join(","));
}

function closing() {
  const m = new Map([
    [1, 1],
    [2, 2],
    [3, 3],
    [4, 4],
  ]);
  let h = m.values().map((x) => x);
  console.log("some", h.some((x) => x == 2), `[${[...h].join(",")}]`);
  h = m.values().map((x) => x);
  console.log("find", h.find((x) => x == 2), `[${[...h].join(",")}]`);
  h = m.values().map((x) => x);
  console.log("every", h.every((x) => x < 2), `[${[...h].join(",")}]`);
  h = m.values().map((x) => x);
  for (const x of h) {
    if (x == 2) {
      break;
    }
  }
  console.log("break", `[${[...h].join(",")}]`);
  h = m.values().map((x) => x);
  const t = h.take(1);
  console.log("take", [...t].join(","), `[${[...h].join(",")}]`);
  h = m.values().map((x) => x);
  const f = h.filter((x) => x > 1);
  console.log("filter", show(f.next()), [...h].join(","));
}

function counts() {
  const m = new Map([
    [1, 1],
    [2, 2],
    [3, 3],
    [4, 4],
  ]);
  const ns = [2.7, 1.5, -0.5, 0, Infinity, 9];
  for (const n of ns) {
    const take = [...m.values().take(n)].join(",");
    const drop = [...m.values().drop(n)].join(",");
    console.log(`${n}: take [${take}] drop [${drop}]`);
  }
}

function throwing() {
  const m = new Map([
    ["a", 1],
    ["b", -1],
    ["c", 3],
  ]);
  try {
    const f = m.values().filter((v) => {
      if (v < 0) {
        throw new Error("negative");
      }
      return v > 0;
    });
    console.log("made");
    for (const v of f) {
      console.log("got", v);
    }
  } catch (e) {
    console.log("caught", e.message);
  }
  try {
    const doubled = m.values().map((v) => {
      if (v < 0) {
        throw new RangeError("below zero");
      }
      return v * 2;
    });
    console.log([...doubled].join(","));
  } catch (e) {
    console.log("caught", e.message);
  }
  try {
    const chained = m
      .values()
      .filter((v) => {
        if (v < 0) {
          throw new Error("in a chain");
        }
        return true;
      })
      .map((v) => v + 1)
      .filter((v) => v > 0);
    for (const v of chained) {
      console.log("chained", v);
    }
  } catch (e) {
    console.log("caught", e.message);
  }
  try {
    m.values().forEach((v) => {
      if (v < 0) {
        throw new Error("in forEach");
      }
      console.log("each", v);
    });
  } catch (e) {
    console.log("caught", e.message);
  }
}

function reduces() {
  const m = new Map([
    ["a", 1],
    ["b", 2],
    ["c", 3],
  ]);
  console.log(m.values().reduce((a, b) => a + b));
  console.log(m.values().reduce((a, b) => a + b, 10));
  console.log(m.keys().reduce((a, b, i) => `${a}:${b}@${i}`));
  console.log(m.keys().reduce((a, b, i) => `${a}:${b}@${i}`, "start"));
  const one = new Set([7]);
  console.log(one.values().reduce((a, b) => a * b));
}

function joins(b) {
  const m = new Map([
    ["a", 1],
    ["b", 2],
    ["c", 3],
  ]);
  const mo = b ? m : undefined;
  const twice = (v) => v * 2;
  console.log([...(b ? m.values().map(twice) : [])].join(","));
  console.log([...(mo?.keys().filter((k) => k > "a") ?? [])].join(","));
  console.log([...(b ? m.keys() : m.keys().map((k) => k.toUpperCase()))].join(","));
  const out = [0];
  out.push(...m.values().map(twice));
  out.push(...m.values().filter((v) => v > 1));
  console.log(out.join(","));
  console.log(Array.from(b ? m.values().take(2) : []).join(","));
}

function liveJoins(b) {
  const m = new Map([
    ["a", 1],
    ["b", 2],
    ["c", 3],
  ]);
  const it = b ? m.keys() : [];
  m.set("z", 26);
  const seen = [];
  for (const k of it) {
    seen.push(k);
  }
  console.log("stored", seen.join(","));
  const vs = b ? m.values() : [];
  const first = [];
  for (const v of vs) {
    first.push(v);
    if (v == 1) {
      break;
    }
  }
  const rest = [];
  for (const v of vs) {
    rest.push(v);
  }
  console.log("resumed", first.join(","), rest.join(","));
  const ks = m.keys() ?? [];
  const visited = [];
  for (const k of ks) {
    visited.push(k);
    if (k == "a") {
      m.delete("b");
    }
  }
  console.log("deleted", visited.join(","));
  const arr = ["x", "y"];
  const both = b ? arr : m.keys();
  console.log("array arm", [...both].join(","));
}

function viaAny() {
  const m = new Map([
    ["a", 1],
    ["b", 2],
    ["c", 3],
    ["d", 4],
  ]);
  const h = m.keys().filter((k) => k > "a");
  console.log([...h].join(","));
  const h2 = m.values().map((v) => v * 10);
  console.log(firstOf(h2), firstOf(h2));
  let total = 0;
  for (const v of h2) {
    total += v;
  }
  console.log(total, firstOf(h2));
}

function firstOf(x) {
  for (const v of x) {
    return `${v}`;
  }
  return "none";
}

function throwCloses() {
  // A callback that throws closes the helper it reads, as Node's do.
  const m = new Map([
    ["a", 1],
    ["b", 2],
    ["c", 3],
  ]);
  const shapes = ["map", "some", "every", "find", "forEach", "reduce", "filter", "flatMap"];
  for (const shape of shapes) {
    const src = m.values().filter((v) => v > 0);
    try {
      if (shape == "map") {
        src.map((v) => boom(v)).next();
      } else if (shape == "some") {
        src.some((v) => boom(v) > 9);
      } else if (shape == "every") {
        src.every((v) => boom(v) > 0);
      } else if (shape == "find") {
        src.find((v) => boom(v) > 9);
      } else if (shape == "forEach") {
        src.forEach((v) => {
          boom(v);
        });
      } else if (shape == "reduce") {
        src.reduce((a, v) => a + boom(v), 0);
      } else if (shape == "filter") {
        src.filter((v) => boom(v) > 0).next();
      } else {
        src.flatMap((v) => [boom(v)]).next();
      }
    } catch (e) {
      console.log(shape, "caught", e.message, `[${[...src].join(",")}]`);
    }
  }
}

function boom(v) {
  if (v == 1) {
    throw new Error("boom");
  }
  return v;
}

function main() {
  order();
  stops();
  closing();
  counts();
  throwing();
  reduces();
  joins(true);
  liveJoins(true);
  viaAny();
  throwCloses();
}

main();
