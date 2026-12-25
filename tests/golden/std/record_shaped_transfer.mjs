// Twin of record_shaped_transfer.velt: what another task receives is a structured clone.

async function main() {
  const received = [];
  const send = async (r) => received.push(structuredClone(r));
  const lit = { id: 1, cls: "row", n: [1, 2] };
  await send(lit);
  const spread = { ...lit, id: 2 };
  await send(spread);
  const shared = [3];
  const moved = { id: 3, cls: "moved", n: shared };
  await send(moved);
  shared.push(99);
  await send({ id: 4, cls: "inline" });
  console.log(shared.join(","));
  const out = [];
  for (const r of received) {
    r.seen = true;
    r.id = r.id + 10;
    out.push(`${JSON.stringify(r)} ${Object.keys(r).join(",")}`);
  }
  console.log(out.join(" | "));
  console.log(JSON.stringify(lit), JSON.stringify(spread));
  const nums = { id: 1, n: 2, k: 3 };
  const copy = structuredClone(nums);
  copy.id = 3;
  console.log(JSON.stringify(copy), JSON.stringify(nums), Object.keys(copy).join(","));
}

main();
