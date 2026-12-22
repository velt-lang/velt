// Props split as sigx's `splitComponentProps` does it: a rest pattern peels a few keys off a
// `Record<string, any>`, then `{ ...rest }` makes the record the component keeps. The spread of a
// record no other reference reaches gives it back instead of copying it (#379). The second loop
// spreads a record that is still used, which copies as before.
// Rows: bench/any_box_share/rows.sh (instructions), VELT_RC_STATS=1 (heap blocks).
function split(props: Record<string, any>): Record<string, any> {
  const { children, slots, key, ref, ...rest } = props;
  const out: Record<string, any> = { ...rest };
  if (children != null) {
    out.hasChildren = true;
  }
  return out;
}

function main() {
  let total = 0;
  for (let i = 0; i < 100000; i++) {
    const props: Record<string, any> = { id: i, title: "t", depth: 3, children: i % 2 == 0 ? null : [i], key: i };
    total += Object.keys(split(props)).length;
  }
  let kept = 0;
  const base: Record<string, any> = { a: 1, b: 2, c: 3 };
  for (let i = 0; i < 100000; i++) {
    const copy: Record<string, any> = { ...base };
    copy.i = i;
    kept += Object.keys(copy).length;
  }
  console.log(total, kept, Object.keys(base).length);
}

main();
