// Node twin of record_rest_taken_defined.velt.
const SYM = Symbol("tag");

function make(i) {
  return { a: i, b: i + 1, c: i + 2, d: i + 3 };
}

function withAccessor() {
  let reads = 0;
  const r = make(1);
  Object.defineProperty(r, "g", {
    get() {
      reads++;
      return 7;
    },
    enumerable: false,
    configurable: true,
  });
  const { a, ...rest } = r;
  return `${reads} ${"g" in rest} ${Object.keys(rest)} ${JSON.stringify(rest)}`;
}

function withHidden() {
  const r = make(1);
  Object.defineProperty(r, "h", { value: 5, enumerable: false, writable: true, configurable: true });
  const { a, ...rest } = r;
  return `${"h" in rest} ${Object.keys(rest)} ${JSON.stringify(rest)}`;
}

function tagged() {
  const r = make(1);
  r[SYM] = 7;
  return r;
}

function tagRest() {
  const { a, ...rest } = tagged();
  return `${rest[SYM]} ${JSON.stringify(rest)}`;
}

function tagRestShared() {
  const r = tagged();
  const { a, ...rest } = r;
  rest[SYM] = 8;
  return `${r[SYM]} ${rest[SYM]}`;
}

function main() {
  console.log(withAccessor());
  console.log(withHidden());
  console.log(tagRest());
  console.log(tagRestShared());

  let sum = 0;
  for (let i = 0; i < 1000; i++) {
    const { a, ...rest } = make(i);
    sum += rest.b + a;
  }
  console.log(sum);
}

main();
