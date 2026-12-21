// `x.length as number` through `any` (#379): arrays of several lengths, picked from a list at
// run time (read from the header without a box), and a string and an object with a `length`
// field, which take the member read as before.
function len(x: any): number {
  return x.length as number;
}

function main() {
  const lists: any[] = [];
  for (let k = 0; k < 8; k++) {
    const xs: number[] = [];
    for (let j = 0; j < k; j++) {
      xs.push(j);
    }
    lists.push(xs);
  }
  const others: any[] = ["hello", { length: 3 }];
  let total = 0;
  for (let i = 0; i < 200000; i++) {
    total += len(lists[i % 8]);
    if (i % 4 === 0) {
      total += len(others[(i >> 2) % 2]);
    }
  }
  console.log(total);
}
main();
