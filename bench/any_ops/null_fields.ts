// Object literals with `null` and `undefined` held as `any` (sigx's vnodes: `dom: null`,
// `key: null`, a component context's `el: null`), made and dropped in a loop, and `null`
// returned as an `any`. Each `null` was a heap box of its own; it is one immortal box (#379).
// Rows: bench/any_box_share/rows.sh (instructions), VELT_RC_STATS=1 (heap blocks).
interface VNode {
  type: string;
  props: any;
  key: any;
  dom: any;
  parent: any;
  children: any;
}

function normalizeKey(k: unknown): string | null {
  return k == null ? null : typeof k === "string" ? k : String(k);
}

function vnode(type: string, props: any, key: unknown): VNode {
  return { type, props, key: normalizeKey(key), dom: null, parent: null, children: undefined };
}

function firstNull(xs: any[]): any {
  for (const x of xs) {
    if (x !== null) {
      return x;
    }
  }
  return null;
}

function main() {
  const kept: VNode[] = [];
  let keyed = 0;
  let found = 0;
  for (let round = 0; round < 200; round++) {
    kept.length = 0;
    for (let i = 0; i < 1000; i++) {
      const v = vnode("div", null, i % 4 == 0 ? i : null);
      if (v.key !== null) {
        keyed++;
      }
      kept.push(v);
    }
    const parts: any[] = [kept[0].dom, kept[1].parent, kept[2].props];
    if (firstNull(parts) === null) {
      found++;
    }
  }
  console.log(kept.length, keyed, found, JSON.stringify(kept[4]));
}

main();
