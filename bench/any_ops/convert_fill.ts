// Conversions from `any` that build an object type from another object's members
// (any_object_fill.rs): a flat type, and a list of 20 objects whose type holds itself, which the
// conversion's memo of what it built covers (#2422: a cyclic value converts to a cyclic one).
// `bench/any_ops/count.sh <velt> <std> <rt> bench/any_ops/convert_fill.ts`.
type Flat = { v: number; name: string };
type L = { v: number; next: L | null };

function main(): void {
  const srcs: any[] = [];
  for (let i = 0; i < 100; i++) {
    srcs.push({ name: "n" + i, v: i, extra: true });
  }
  let list: any = null;
  for (let i = 0; i < 20; i++) {
    list = { v: i, next: list, tag: "x" };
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
