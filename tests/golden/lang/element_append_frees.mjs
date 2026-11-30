// Node twin of element_append_frees.velt: the same program with its types removed.
class Row {
  out = "";
}

function f(n) {
  return "abcdefgh".repeat(n % 3);
}

function main() {
  const rows = ["", ""];
  let j = 0;
  for (let n = 0; n < 100; n++) {
    rows[0] += String(j++);
  }
  for (let n = 0; n < 100; n++) {
    rows[1] += "y" + (j = j + 1);
  }
  for (let n = 0; n < 100; n++) {
    rows[n % 1] += f(n);
  }
  const t = "abcdef";
  for (let n = 0; n < 100; n++) {
    rows[1] += t.slice(0, 2) + "x";
  }
  for (let n = 0; n < 100; n++) {
    rows[0] += "abc".slice(0, j++ % 3);
  }
  const objs = [new Row()];
  for (let n = 0; n < 100; n++) {
    objs[0].out += String(j++);
  }
  console.log(rows[0].length, rows[1].length, objs[0].out.length);
  console.log(rows[0].slice(0, 12), rows[1].slice(-8), objs[0].out.slice(0, 9));
}

main();
