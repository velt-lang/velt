// convert_fill.ts with sources that have only the target types' keys (#5360): what a conversion
// from `any` costs where a target type can keep extra keys (another source type has a key it
// lacks) and the object has none, the common case.
// `bench/any_ops/count.sh <velt> <std> <rt> bench/any_ops/convert_fill_own_keys.ts`.
type Flat = { v: number; name: string };
type L = { v: number; next: L | null };

function main(): void {
  const srcs: any[] = [];
  for (let i = 0; i < 100; i++) {
    srcs.push({ name: "n" + i, v: i });
  }
  let list: any = null;
  for (let i = 0; i < 20; i++) {
    list = { v: i, next: list };
  }
  let n = 0;
  for (let r = 0; r < 2000; r++) {
    for (const s of srcs) {
      const f: Flat = s;
      n += f.v;
    }
    const l: L = list;
    n += l.v;
  }
  console.log(n);
}

main();
