// A record given to a function that takes a record of a wider value type and only walks it with
// `for...in` is copied for the call (#379, `record_copy_call_local`): the walk's own reads of
// the copy, also through a `const` that borrows a part of it, are reads. Writes to the record
// before and after the call show as in JavaScript, where both are one object.

function walk(obj) {
  let s = "";
  for (const k in obj) {
    s += `${k}=${String(obj[k])};`;
  }
  return s;
}

function count(obj, stop) {
  let n = 0;
  for (const k in obj) {
    if (k === stop) break;
    n++;
  }
  return n;
}

function main() {
  const m = { name: "a", content: "b" };
  console.log(walk(m), count(m, "content"));
  m.name = "c";
  m["lang"] = "en";
  console.log(walk(m), count(m, "none"));
  // Deleted and added again: the entries are renumbered on the way.
  for (let i = 0; i < 40; i++) {
    m[`k${i}`] = String(i);
  }
  for (let i = 0; i < 39; i++) {
    delete m[`k${i}`];
  }
  m["content"] = "d";
  console.log(walk(m), count(m, "k39"));
  const none = {};
  console.log(walk(none) === "", count(none, "x"));
  none["late"] = "1";
  console.log(walk(none));
}
main();
