// Each way a program reaches a getter of a std class, each with a getter no other line names: a
// getter that is left out of a program must be one it can't read. No `any`, which makes them all live
// (getters_by_run_time_key.velt).
class Page extends URL {
  title = "page";
}

class Local extends Error {
  describe() {
    return "local";
  }
}

function named(n) {
  return n.name + n.describe();
}

function main() {
  const u = new URL("http://user:pw@example.com:8080/a/b?c=1#d");
  const { hostname, port: gate } = u;
  console.log(hostname, gate);
  console.log(u["protocol"], `${u.search}`);
  console.log(JSON.stringify({ u }), String(u));
  console.log(new Page("http://a.b/c").origin);
  console.log(named(new Local("m")));
  const m = /(?<y>\d+)(z)?/.exec("in 2024");
  if (m != null) {
    const { groups } = m;
    console.log(groups?.y, m.length, [...m.slice(1)].length);
  }
  const maps = [new Map([["k", 1]]), new Map()];
  console.log(maps.map(({ size }) => size).join());
  console.log(new Uint8Array([1, 2]).byteLength, Object.keys({ ...{ a: 1 } }).length);
}

main();
