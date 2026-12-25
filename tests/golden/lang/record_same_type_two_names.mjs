// One record given to a function twice: both parameters are the one object, so a write through
// one shows through the other, in the function's body, in a function it calls, in a closure and
// in a loop over the record's keys. (Where the parameters' record types differ the conversion
// would copy, and is an error: `errors/record_copy_callee_write`.)

function write(m, value) {
  m["content"] = value;
}

function body(obj, m) {
  m["content"] = "new";
  return String(obj["content"]);
}

function callee(obj, m) {
  write(m, "newer");
  return String(obj["content"]);
}

function closure(obj, f) {
  f();
  return String(obj["content"]);
}

function loop(obj, m) {
  let s = "";
  for (const k in obj) {
    m["content"] = "in the loop";
    s += `${k}=${String(obj[k])};`;
  }
  return s;
}

function main() {
  const m = { name: "a", content: "b" };
  console.log(body(m, m));
  console.log(callee(m, m));
  console.log(closure(m, () => write(m, "newest")));
  console.log(loop(m, m));
  console.log(m["content"]);
}
main();
