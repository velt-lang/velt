class Label {
  name = "k";
  text() {
    return "label " + this.name;
  }
}

function make(over) {
  let custom = null;
  const set = (f) => {
    custom = f;
  };
  if (over) {
    set(() => "custom " + over);
  }
  return { n: 1, custom };
}

function main() {
  console.log(new Label().text());
  const { n, custom } = make(true);
  if (custom) {
    console.log(custom(), n);
  }
  const m = make(false);
  const c = m.custom;
  console.log(m.custom === null, c === null);
  const again = make(true).custom;
  console.log(again === null ? "none" : again());
}

main();
