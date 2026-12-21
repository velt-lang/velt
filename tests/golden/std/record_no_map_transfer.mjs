// Twin of record_no_map_transfer.velt: what another task receives is a structured clone.

async function main() {
  const received = [];
  const send = async (r) => received.push(structuredClone(r));
  const lit = { id: 1, cls: "row" };
  const empty = {};
  const copy = { ...lit };
  await send(empty);
  await send(copy);
  await send(lit);
  const out = [];
  let i = 0;
  for (const r of received) {
    out.push(`${JSON.stringify(r)} ${Object.keys(r).length}`);
    r.seen = i;
    out.push(JSON.stringify(r));
    i++;
  }
  console.log(out.join(" | "));

  const target = { a: 1, b: 2 };
  const p = new Proxy(target, {});
  console.log(Reflect.ownKeys(p).join(","), Reflect.has(p, "a"), Reflect.get(p, "b"));
  const none = {};
  const q = new Proxy(none, {});
  console.log(Reflect.ownKeys(q).length, Reflect.has(q, "a"), JSON.stringify(q));
  Reflect.set(q, "z", 26);
  console.log(JSON.stringify(none), Object.keys(none).join(","));
}

main();
