// Node twin of any_null_box_heap.velt.
function make(tag) {
  return { tag, key: null, dom: null, parent: undefined };
}

function nothing() {
  return null;
}

function orNull(x = null) {
  return x;
}

function main() {
  const flags = [true, null];
  const maybe = [false, undefined];
  const slots = [0, 0, 0, 0, 0, 0, 0];
  let nulls = 0;
  for (let i = 0; i < 2000; i++) {
    const n = make("div");
    slots[0] = n.key;
    slots[1] = n.dom;
    slots[2] = nothing();
    slots[3] = orNull();
    const f = flags[1];
    slots[4] = f;
    const m = maybe[1];
    slots[5] = m;
    const copy = slots[1];
    slots[6] = copy;
    if (slots[0] === null && slots[2] == undefined && copy === null) {
      nulls++;
    }
  }
  console.log(nulls, slots);
  console.log(typeof slots[0], slots[0] === undefined, slots[5] === undefined, slots[5] === null);
  console.log(slots[4] === slots[1], slots[4] == slots[5], String(slots[3]), `${slots[2]}`);
  console.log(JSON.stringify(make("p")), JSON.stringify(slots));
  const t = flags[0];
  const u = maybe[0];
  console.log(t, u, t === true, u === false);
}

main();
