function match() {
  return /(?<year>\d+)-(?<month>\d+)/.exec("on 2024-05");
}

function url() {
  return new URL("http://user@example.com:8080/a?b=1#c");
}

function join(a, b) {
  return a + b;
}

function main() {
  const m = match();
  console.log(m[join("gro", "ups")].year, m[join("len", "gth")], m[join("in", "dex")]);
  const u = url();
  console.log(u[join("ho", "st")], u[join("ori", "gin")], u[join("search", "Params")].get("b"));
  const seen = match();
  console.log(seen);
  console.log(`${match()}`, String(url()));
  const re = /x/gi;
  console.log(re[join("sou", "rce")], re[join("last", "Index")], [re]);
}

main();
