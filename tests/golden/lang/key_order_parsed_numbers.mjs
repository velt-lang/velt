// The Node twin of tests/golden/lang/key_order_parsed_numbers.velt (the same program without its
// types).
function main() {
  const text =
    '[{"a":1,"s":"in order","b":2,"c":3,"d":4,"t":true},' +
    '{"s":"s first","b":-0.5,"a":7,"t":false,"d":1e21},' +
    '{"c":0.1,"t":true,"a":-0,"d":123.456,"s":"c first","b":1e-7},' +
    '{"b":2.5,"c":-3,"a":1.5,"s":"b c a","t":false,"d":null},' +
    '{"t":true,"d":5,"c":6,"b":7,"s":"t first","a":8}]';
  const xs = JSON.parse(text);
  for (const x of xs) {
    console.log(JSON.stringify(x));
  }
  const y = xs[1];
  y.a = NaN;
  y.b = Infinity;
  y.c = -Infinity;
  console.log(JSON.stringify(y));
  const z = xs[3];
  z.c = undefined;
  z.d = 0.30000000000000004;
  console.log(JSON.stringify(z), Object.keys(z).join(","));
  const ot =
    '{"y":2,"inner":{"s":"nested","b":4,"a":3,"t":true,"d":9.75},"x":1}';
  const o = JSON.parse(ot);
  console.log(JSON.stringify(o), JSON.stringify(o) == ot);
  console.log(JSON.stringify(xs, null, 1).length);
}

main();
