// Node twin of key_order_std_type.velt.
function main() {
  const pkg = { version: "0.1.0", name: "kit", description: "tools" };
  console.log(Object.keys(pkg).join(","));
  const ks = [];
  for (const k in pkg) {
    ks.push(k);
  }
  console.log(ks.join(","));
  console.log(pkg);
}

main();
