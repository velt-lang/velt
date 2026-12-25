// check: no leaks
// The string methods that take a pattern, on a string held as `any` (#5600): a `RegExp` is used
// as one, where `replace` and `split` took its text and gave the string back unchanged, and a
// function as the replacement is called. `match`, `matchAll` and `search` work too.
const z = "x-y x_z";
const re = /x(.)(\w)/;
const all = /x(?<sep>.)(\w)/g;

function name(dflt) {
  return dflt.replace(/-/g, "_");
}

class Upper {
  [Symbol.replace](s, w) {
    return s.toUpperCase() + w;
  }
}

function main() {
  console.log(z.replace(/x/, "k"), z.replace(/x/g, "k"), z.replace(re, "<$2$1$&$$>"));
  console.log(z.replace(all, "[$<sep>]"), z.replaceAll(/[-_]/g, "+"), name("a-b-c"));
  console.log(z.split(/-/).length, z.split(/[-_ ]/).join("|"), z.split(/(-)/), z.split(/x/, 2));
  console.log(z.split(/-/, 0).length, z.split("").length, z.split(/(?:)/).length);

  const m = z.match(/y/);
  console.log(m[0], m.index, z.match(/q/), z.match(/x./g), z.match(all).length);
  const named = z.match(/x(?<sep>.)/);
  console.log(named[1], named.groups.sep, named.index);
  for (const found of z.matchAll(all)) {
    console.log(found[0], found.index, found.groups.sep);
  }
  console.log(z.search(/y/), z.search(/q/), z.search(all));

  console.log(
    z.replace(re, (whole, a, b, at, s) => `${b}${a}${at}${s.length}`),
  );
  console.log(z.replace(/[a-z]/g, (c) => c.toUpperCase()), z.replace(/q/, () => "never"));
  console.log(z.replace(all, (...args) => String(args.length) + args[5].sep));
  console.log(
    z.replace("x", (c, at) => c + at),
    z.replaceAll("x", (c, at) => c + at),
  );

  const sticky = /x./y;
  sticky.lastIndex = 4;
  console.log(z.replace(sticky, "S"), sticky.lastIndex, z.replace(sticky, "S"), sticky.lastIndex);
  all.lastIndex = 3;
  console.log(z.replace(all, "*"), all.lastIndex);

  // Reached through a member, its state is the member's.
  const o = { re: /[xz]/g, y: { re: /z/y } };
  o.re.lastIndex = 2;
  console.log(z.replace(o.re, "."), z.split(o.re).length, z.match(o.re).length, o.re.lastIndex);
  o.y.re.lastIndex = 6;
  console.log(z.search(o.y.re), o.y.re.lastIndex, z.match(o.y.re)[0], o.y.re.lastIndex);

  const upper = new Upper();
  console.log(z.replace(upper, "!"), z.replace(null, "n"), z.replace("x", undefined));
}

main();
