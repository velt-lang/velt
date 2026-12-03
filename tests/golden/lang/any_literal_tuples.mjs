// Node twin of any_literal_tuples.velt: prints its .out.
function make(n) {
  return { pair: [n, "p"], name: "h" + n };
}

function direct() {
  const h = make(1);
  const h2 = h;
  h.pair[0] = 5;
  console.log(h2.pair[0], h.pair[0]);
  h2.pair[0] += 2;
  console.log(h.pair[0], JSON.stringify([h, h2]));
}

function inArray() {
  const h = make(2);
  const list = [h, h];
  list[1].pair[0] = 8;
  console.log(list[0].pair[0], h.pair[0]);
}

function viaParam(v) {
  v.pair[0] = 30;
}

function param() {
  const h = make(3);
  viaParam(h);
  console.log(h.pair[0]);
}

function closure() {
  const h = make(4);
  const set = (n) => {
    h.pair[0] = n;
  };
  const h2 = h;
  set(40);
  console.log(h2.pair[0]);
}

function taken() {
  const h = make(6);
  const h2 = h;
  const p = h.pair;
  p[0] = 60;
  console.log(h2.pair[0], p[0]);
}

async function later() {
  const h = make(5);
  const h2 = h;
  await (async () => {
    h2.pair[0] = 50;
  })();
  console.log(h.pair[0]);
}

direct();
inArray();
param();
closure();
taken();
later();
