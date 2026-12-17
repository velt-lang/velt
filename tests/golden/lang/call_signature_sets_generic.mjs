// Node twin of call_signature_sets_generic.velt.
function createTracking(seen) {
  return function tracking(initial, name) {
    if (name !== undefined && !seen.has(name)) {
      seen.set(name, typeof initial);
    }
    return initial;
  };
}

function main() {
  const seen = new Map();
  const signal = createTracking(seen);
  const count = signal(3, "count");
  const label = signal("hi", "label");
  const flag = signal(true);
  const list = signal([1, 2], "list");
  const again = signal(4, "count");
  console.log(count + again, label.toUpperCase(), flag, list.length);
  console.log([...seen.entries()].map(([k, v]) => k + "=" + v).join(" "));
}

main();
