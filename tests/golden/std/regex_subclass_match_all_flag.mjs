// The Node twin of tests/golden/std/regex_subclass_match_all_flag.velt. Node's uncaught
// TypeError is written as Velt's panic is: its message on stderr, exit 101.
class Own extends RegExp {
  [Symbol.matchAll](s) {
    console.log("own matchAll of", s);
    return [];
  }
}

function count(s, re) {
  return [...s.matchAll(re)].length;
}

try {
  console.log(count("aXa", new Own("a", "g")));
  console.log(count("aXa", /a/g));
  console.log(count("aXa", new Own("a")));
  console.log("not reached");
} catch (e) {
  process.stderr.write(`${e.name}: ${e.message}\n`);
  process.exitCode = 101;
}
