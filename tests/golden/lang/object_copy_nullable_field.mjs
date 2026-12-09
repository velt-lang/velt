





function tagged(n) {
  return `${n.name} ${n.tags === null ? "-" : n.tags.join(",")}`;
}

function counted(m) {
  return `${m.name} ${m.count === undefined ? "?" : m.count + 1}`;
}

function linked(b) {
  return `${b.id} ${b.next === null ? "end" : b.next.v}`;
}

function main() {
  const n = { name: "n", tags: ["a", "b"] };
  console.log(tagged(n));
  const k = { name: "k", tags: null };
  console.log(tagged(k));
  console.log(counted({ name: "m", count: 2 }));
  const m = { name: "m2", count: 5 };
  console.log(counted(m));
  const b = { id: 1, next: { v: "x" } };
  console.log(linked(b));
  const list = [n, { name: "z", tags: null }];
  console.log(list.map(tagged).join(" | "));
  n.tags.push("c");
  console.log(tagged(n), n.tags.length);
}

main();
