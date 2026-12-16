// Node twin of closure_capture_changed_method.velt.
class Reg {
  items = [];

  addRun(f) {
    this.items.push(this.items.length);
    const a = f();
    this.items.push(this.items.length);
    return a * 10 + f();
  }
}

function main() {
  const r = new Reg();
  console.log(r.addRun(() => r.items.length));
  console.log(r.addRun(() => r.items[0] + 1));
  console.log(r.items.join(","));
}

main();
