function fail(m) {
  throw new Error(m);
}

function c(k) {
  do {
    fail("c" + k);
  } while (k > 0);
}

function d(k) {
  do {
    if (k > 5) {
      return k;
    }
    fail("d" + k);
  } while (k > 0);
}

function e(k) {
  let i = 0;
  do {
    i++;
    if (i > k) {
      break;
    }
  } while (true);
  return i;
}

function f(k) {
  outer: do {
    do {
      if (k > 1) {
        break outer;
      }
      fail("f" + k);
    } while (k > 0);
  } while (k > 0);
  return k * 10;
}

function g(k) {
  while (true) {
    fail("g" + k);
    break;
  }
}

function main() {
  for (const run of [() => c(1), () => d(7), () => d(2), () => e(3), () => f(2), () => f(0)]) {
    try {
      console.log(run());
    } catch (err) {
      console.log("caught", (err).message);
    }
  }
  try {
    console.log(g(1));
  } catch (err) {
    console.log("caught", (err).message);
  }
}

main();
