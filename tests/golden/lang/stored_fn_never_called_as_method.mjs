class Label {
  name = "k";
  text() {
    return "label " + this.name;
  }
}

class A {
  tag = "A";
  who() {
    return "who:" + this.tag;
  }
}

function tagged(pick) {
  let who = () => "lit";
  if (pick) {
    who = () => "picked";
  }
  return { tag: "O", who };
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
  const a = new A();
  const { tag, who } = tagged(true);
  console.log(a.who(), tag, who(), tagged(false).tag);
}

main();
