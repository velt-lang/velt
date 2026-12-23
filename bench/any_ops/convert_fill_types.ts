// Conversions from `any` to one object type from nine others, each with a key of its own the type
// lacks: more types than a pointer to the source can name (velt_vir extra_tags.rs).
// `bench/any_ops/count.sh <velt> <std> <rt> bench/any_ops/convert_fill_types.ts`.
type Flat = { v: number; name: string };
function main(): void {
  const srcs: any[] = [];
  for (let i = 0; i < 20; i++) {
    srcs.push({ name: "n" + i, v: i, e1: true });
    srcs.push({ name: "n" + i, v: i, e2: true });
    srcs.push({ name: "n" + i, v: i, e3: true });
    srcs.push({ name: "n" + i, v: i, e4: true });
    srcs.push({ name: "n" + i, v: i, e5: true });
    srcs.push({ name: "n" + i, v: i, e6: true });
    srcs.push({ name: "n" + i, v: i, e7: true });
    srcs.push({ name: "n" + i, v: i, e8: true });
    srcs.push({ name: "n" + i, v: i, e9: true });
  }
  let n = srcs[0].v;
  for (let r = 0; r < 1000; r++) for (const s of srcs) { const f: Flat = s; n += f.v; }
  console.log(n);
}
main();
