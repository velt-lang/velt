// Node twin of key_order_parsed_written.velt.
class Stamp {
  constructor(n) {
    this.n = n;
  }
  toJSON() {
    console.log("toJSON", this.n);
    return `stamp ${this.n}`;
  }
}

function main() {
  const rows = JSON.parse(
    '[{"d":true,"b":"one"},{"e":[1,2],"d":false,"c":null,"b":"two","a":2},' +
      '{"b":"th,r{e}e\\"","a":3,"d":true},{"c":"é日本😀,{","d":false,"b":"ü","e":[]},' +
      '{"a":5,"b":"five","c":"c","d":true,"e":[5]},{"d":true,"zz":{"k":[1,{"q":2}]},"b":"six","d":false,"b":"six2"}]',
  );
  // Velt's type has no `zz`: its reader skips the key.
  delete rows[5].zz;
  for (const r of rows) {
    console.log(JSON.stringify(r), Object.keys(r).join(","));
  }
  console.log(JSON.stringify(rows));
  console.log(JSON.stringify(rows[1], null, 2));
  for (const k in rows[3]) {
    console.log("in", k);
  }
  console.log(rows[2]);
  const copy = { ...rows[3] };
  console.log(JSON.stringify(copy), Object.keys(copy).join(","));
  rows[0].a = 10;
  rows[0].c = "late";
  console.log(JSON.stringify(rows[0]));

  const ot =
    '{"tags":{"t1":{"y":"ty","x":1}},"list":[{"x":2,"y":"a"},{"y":"b","x":3}],' +
    '"inner":{"y":"in","x":4},"name":"outer"}';
  const o = JSON.parse(ot);
  console.log(JSON.stringify(o) == ot, JSON.stringify(o));
  console.log(o);

  const wt = JSON.parse('{"tree":{"kids":[{"kids":[],"label":"leaf"}],"label":"root"},"w":1}');
  console.log(JSON.stringify(wt));

  const ws = JSON.parse('{"t":{"n":4},"q":"qq","s":{"n":3},"p":7}');
  // Velt's reader builds the `Stamp` the type names.
  ws.s = new Stamp(ws.s.n);
  ws.t = new Stamp(ws.t.n);
  console.log(JSON.stringify(ws));
  const seen = [];
  const replaced = JSON.stringify(ws, (k, v) => {
    seen.push(k);
    return v;
  });
  console.log(replaced, seen.join(","));
  const keys = [];
  const r1 = JSON.stringify(rows[1], (k, v) => {
    keys.push(k);
    return v;
  });
  console.log(r1, keys.join(","));
  console.log(JSON.stringify(rows[1], ["d", "a", "b"]));
}
main();
