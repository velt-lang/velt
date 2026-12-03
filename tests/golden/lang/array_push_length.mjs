// The Node twin of tests/golden/lang/array_push_length.velt (the same program without its types).
function add(p      , name        )         {
  return p.children.push({ name, children: [] });
}

function grow   (xs     , x   )         {
  return xs.push(x);
}

function inferred(xs          , x        ) {
  return xs.push(x);
}

let made = 0;
function make()           {
  made++;
  return [1, 2];
}

class Stack    {
  items      = [];
  push(x   )       {
    this.items.push(x);
  }
  count(x   )         {
    return this.items.push(x);
  }
}

function each(f                     )       {
  f(1);
  f(2);
}

function twice(f                       )         {
  f(3);
  return f(4);
}

function log(s        )       {
  console.log("log", s);
}

function main() {
  // A value: a variable, an operand, an argument, a condition.
  const a           = [];
  const n = a.push(1);
  console.log(n, a.push(2), a.push(3) + 0.5, a.push(4) / 8, a);
  let last = 0;
  last = a.push(5);
  last += a.push(6);
  console.log(last, `${a.push(7)}`, typeof a.push(8), -a.push(9));
  if (a.push(10) > 9) console.log("ten", a[a.push(11) - 1]);
  const pair                   = [a.push(12), a.push(13)];
  console.log(pair, { n: a.push(14) });

  // No item, several, spread.
  const b = ["a"];
  console.log(b.push(), b.push("b", "c"), b.push(...b), b.push(...["x"], "y", ...[]), b.push(...b, "z"));
  console.log(b.length, b.join(""));

  // Elements that own something, and nested receivers.
  const root       = { name: "root", children: [] };
  console.log(add(root, "a"), add(root, "b"), add(root.children[0], "c"));
  const keep = root.children.length > 1;
  if (keep) {
    console.log(root.children.push({ name: "d", children: [] }));
  }
  const grid             = [[], [1]];
  console.log(grid[1].push(2), grid.push([3]), grid[grid.push([]) - 1].push(9), grid);
  inferred(b, "q");
  console.log(grow([1, 2], 3), grow(["a"], "b"), grow                 (["a"], 2), b.length + 1);

  // A receiver that is a call's result, evaluated once.
  console.log(make().push(3), make().push(3, 4, 5), made);

  // The array pushed to is the one read before the argument runs.
  let c = [1, 2, 3];
  const before = c;
  const change = ()         => {
    c = [];
    return 9;
  };
  console.log(c.push(change()), c.length, before);
  const inner           = [];
  const first = inner.push(0);
  console.log(inner.push(first), inner);

  // Optional chains.
  const maybe                       = a.length > 0 ? [1] : undefined;
  const none                       = a.length > 100 ? [1] : undefined;
  console.log(maybe?.push(2), none?.push(2), maybe .push(3), maybe?.push(4, 5), none?.push(...a));
  const m = new Map                  ([["k", []]]);
  console.log(m.get("k")?.push("v"), m.get("z")?.push("v"), m);
  const o                      = {};
  console.log((o.list ??= []).push(7), (o.list ??= []).push(8), o);

  // Fields and methods: a class's own `push` keeps its result.
  const s = new Stack        ();
  s.push("a");
  console.log(s.count("b"), s.items.push("c"), s.items);

  // Callbacks typed `void` drop it, others give it.
  const out           = [];
  each((x) => out.push(x));
  each((x) => void out.push(x));
  each((x) => {
    out.push(x * 10);
  });
  const pushOut = (x        ) => out.push(x);
  each(pushOut);
  [5, 6].forEach((x) => out.push(x));
  const given = [twice(pushOut), twice((x) => out.push(x))];
  const mapped = [1, 2].map((x) => out.push(x));
  console.log(given, mapped, out);

  // Dropped in a statement: `&&`, `||`, `?:`, parentheses, a `for` update, beside `void` calls.
  const t = out.length > 0;
  t && out.push(100);
  t || out.push(101);
  t && log("and");
  t || log("or");
  t ? out.push(102) : log("else");
  !t ? log("then") : out.push(103);
  t && (t ? log("nested") : out.push(0));
  (out.push(104));
  each((x) => x > 1 && out.push(x));
  each((x) => (x > 1 ? out.push(x) : log("one")));
  for (let i = 0; i < 2; out.push(i), i++) {}
  for (let i = 0; out.push(200 + i) < 33; i++) {}
  console.log(out.slice(13), out.length);

  // Arrays of unions and of `any`.
  const u                      = [];
  console.log(u.push(1), u.push("a", 2), u);
  const dyn      = [1];
  console.log(dyn.push(2), dyn.push(3, 4), dyn.push(), dyn.unshift(0), dyn.unshift(), dyn);
  const view = dyn            ;
  console.log(view.push(5), view.push(6, 7), view.length, dyn.length);
  const anys        = [1, "a"];
  const nums = anys             ;
  console.log(nums.push(true), anys.push(null), anys.length);

  // `unshift`.
  console.log(a.unshift(0) + 0.5, b.unshift("x", "y"), b.unshift(), u.unshift("z"), make().unshift(...[7, 8]) / 8);
  const w = a.unshift(1) > 2 && b.unshift("w");
  console.log(w);
}
main();
