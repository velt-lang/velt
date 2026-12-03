// Node twin of buffer_includes_lengths.velt: the same program without the type annotations.
const lengths = [0, 1, 15, 16, 17, 31, 32, 33, 63, 64, 65, 79, 80, 81, 127, 128, 129, 207, 208, 209, 210, 223, 224, 225, 300];

function countFound(b, from) {
  let found = 0;
  for (let at = 0; at < b.length; at++) {
    b[at] = 7;
    if (b.includes(7, from)) {
      found++;
    }
    b[at] = 1;
  }
  return found;
}

for (const n of lengths) {
  const b = Buffer.alloc(n);
  b.fill(1);
  const line = [
    n,
    countFound(b, 0),
    countFound(b, 5),
    countFound(b, -20),
    countFound(b, n + 3),
    b.includes(7) ? 1 : 0,
    b.includes(1) ? 1 : 0,
    b.includes(1, n) ? 1 : 0,
  ];
  console.log(line.join(" "));
}

const tail = Buffer.alloc(40);
tail[39] = 9;
console.log(tail.includes(9, 39), tail.includes(9, 38), tail.includes(9, 40), tail.includes(0, 39));
const head = Buffer.alloc(40);
head[0] = 9;
console.log(head.includes(9), head.includes(9, 1), head.includes(9, -40), head.includes(9, -39));
