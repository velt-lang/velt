// Node twin of string_drop_paths.velt: the types go, and `main` is a block.

class Fail extends Error {}

/** A string of `n` units built at run time: inline below 24 bytes, on the heap from there. */
function made(n, c) {
  let s = "";
  for (let i = 0; i < n; i++) {
    s += c;
  }
  return s;
}

/** Short-lived strings of every form in a loop; only their lengths and first units leave it. */
function shortLived() {
  let total = 0;
  for (let i = 0; i < 40; i++) {
    const s = `${i * 7919}`;
    const t = i % 3 == 0 ? "static literal" : made(i, i % 2 == 0 ? "é" : "ab");
    total += s.length * 3 + t.length + (t.length > 0 ? t.charCodeAt(0) : 0);
  }
  return total;
}

/** `break` and `continue` with a string local alive, then a read of the last one kept. */
function exits() {
  let kept = "none";
  for (let i = 0; i < 50; i++) {
    const s = made(i % 30, "x") + `${i}`;
    if (i % 4 == 1) {
      continue;
    }
    if (s.length > 25) {
      kept = s;
      break;
    }
    kept = s.slice(0, 3);
  }
  return kept;
}

/** An early return of a string made in the loop, and of one made before it. */
function early(n) {
  const before = made(n, "q");
  for (let i = 0; i < 10; i++) {
    const s = `${before}-${i}`;
    if (i == n) {
      return s;
    }
  }
  return before;
}

/** A throw in the loop body with string locals alive; `finally` and `catch` read them. */
function guarded(n) {
  let log = "";
  for (let i = 0; i < n; i++) {
    let s = made(i * 5, "é");
    try {
      if (i % 3 == 2) {
        throw new Fail(`at ${i}`);
      }
      s = `${s.length}:ok`;
    } catch (e) {
      log += `[${e.message}]`;
    } finally {
      log += `${s.length},`;
    }
  }
  return log;
}

/** Closures that capture a loop's string and read it after the loop. */
function captured() {
  const readers = [];
  for (let i = 0; i < 6; i++) {
    const s = made(i * 6, i % 2 == 0 ? "ab" : "日");
    readers.push(() => `${s.length}/${s.slice(0, 2)}`);
  }
  let shared = "start";
  const peek = () => shared;
  for (let i = 0; i < 4; i++) {
    shared = made(i * 9, "z");
  }
  return readers.map((r) => r()).join(" ") + ` | ${peek().length}`;
}

/** A string dropped on one branch and reassigned on the next iteration, read in between. */
function conditional() {
  let s = "first";
  let out = "";
  for (let i = 0; i < 12; i++) {
    if (i % 3 == 0) {
      s = made(i * 3, "w");
    }
    out += `${s.length}.`;
    if (i % 5 == 4) {
      s = "";
    }
  }
  return out;
}

/** A string moved out of the loop into an array, then read. */
function moved() {
  const kept = [];
  for (let i = 0; i < 8; i++) {
    const s = made(i * 4, "m") + `${i}`;
    if (i % 2 == 0) {
      kept.push(s);
    }
  }
  return kept.map((k) => k.length).join(",");
}

/** A throw that leaves the function with string locals alive; the caller reads its own. */
function thrower(n) {
  const mine = made(n, "t");
  for (let i = 0; i < n; i++) {
    const s = `${mine}${i}`;
    if (i == 3) {
      throw new Fail(s);
    }
  }
  return mine;
}

function unwinds() {
  let out = "";
  for (let n = 1; n < 7; n++) {
    const before = made(n * 5, "u");
    try {
      out += thrower(n).length;
    } catch (e) {
      out += `!${e.message.length}`;
    }
    out += `/${before.length} `;
  }
  return out;
}

/** A string dropped and assigned again in the same iteration, then read. */
function reinit() {
  let out = "";
  for (let i = 0; i < 6; i++) {
    let s = made(i * 7, "r");
    out += s.length;
    s = made(i * 3 + 1, "é");
    out += `:${s.length},`;
  }
  return out;
}

/** Strings kept across `await`s in an async function's loop. */
async function across(n) {
  let out = "";
  for (let i = 0; i < n; i++) {
    const s = made(i * 8, "a");
    await Promise.resolve(0);
    const t = `${i}`;
    await Promise.resolve(0);
    out += `${s.length}-${t} `;
  }
  return out;
}

await (async () => {
  console.log(shortLived());
  console.log(exits());
  console.log(early(3), early(20).length);
  console.log(guarded(8));
  console.log(captured());
  console.log(conditional());
  console.log(moved());
  console.log(unwinds());
  console.log(reinit());
  console.log(await across(5));
})();
