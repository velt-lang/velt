// The Node twin of tests/golden/std/console_format_literal.velt: `console.log` whose format
// string or arguments are of literal types known only when the program runs.

function line(l) {
  return l;
}

function kind(k) {
  return k;
}

function level(n) {
  return n;
}

// The first argument formats.
console.log(line("%s-%s"), kind("idle"), level(2));
console.log(line("%d!"), level(1), kind("load"));
console.log(line("plain"), kind("load"), level(1));
console.log(line("%s-%s"), kind("load"), { a: 1 }, [kind("idle")]);
// It is no format string: printed as it is, with the rest.
console.log(kind("idle"), kind("load"));
console.log(kind("load"), level(2), 1.5, true);
console.log(level(1), kind("idle"), { k: kind("load") });
// A literal format string with arguments of literal types.
console.log("%s/%d/%i", kind("idle"), level(2), level(1));
const k = kind("load");
const n = level(2);
console.log(k, k, n);
console.log(line("%s-%s"), k, n);
