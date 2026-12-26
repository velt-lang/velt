// `xs[i] || b` on an array of booleans: past the end it is `b`, as where the element is `false`.
const flags = [true, false];
const words = ["a", ""];

function either(i, other) {
  const found = flags[i] || other;
  return found;
}

function named(i) {
  const word = words[i] || "none";
  return word;
}

for (const i of [0, 1, 2, -1]) {
  const kept = flags[i] || "no flag";
  const both = (flags[i] || flags[0]) && !flags[i + 1];
  console.log(i, either(i, false), either(i, true), kept, both, named(i));
}
if (flags[5] || flags[1]) {
  console.log("not reached");
}
console.log(flags[1] || flags[0], flags[7] || flags[1], !(flags[2] || flags[1]));
