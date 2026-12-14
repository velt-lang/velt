function main() {
  const rows = [
    [() => 1, () => "x"],
    [() => 2, () => "y"],
  ];
  for (const [f, g] of rows) {
    console.log(`${f()}${g()}`);
  }

  const fs = [() => 3, () => "z", () => true];
  for (const f of fs) {
    console.log(f());
  }
  console.log(fs.map((f) => typeof f()).join(","));

  const withArgs = [(a) => a * 2, (a) => "n" + a];
  for (const f of withArgs) {
    console.log(f(21));
  }

  const same = [(a) => a + 1, (a) => a * 10];
  console.log(same[0](1), same[1](2));
}

main();
