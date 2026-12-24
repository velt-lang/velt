// Twin of any_str_literal_boxes.velt (a channel as an async queue).
function describe(v) {
  if (typeof v == "string") {
    return "s:" + v + ":" + v.length;
  }
  return "other:" + typeof v;
}

function channel() {
  const items = [];
  const waiters = [];
  return {
    async send(v) {
      const w = waiters.shift();
      if (w) w(v);
      else items.push(v);
    },
    receive() {
      if (items.length) return Promise.resolve(items.shift());
      return new Promise((r) => waiters.push(r));
    },
  };
}

async function main() {
  const kept = [];
  let same = 0;
  for (let i = 0; i < 200; i++) {
    const props = { id: i, cls: "row", title: "t", tag: i % 2 == 0 ? "even" : "odd" };
    if (props.cls === "row") {
      same++;
    }
    if (i % 50 == 0) {
      kept.push(props.cls);
      kept.push(props.tag);
    }
  }
  console.log(same, kept.length, kept.join(","));
  const built = ["r", "o", "w"].join("");
  const lit = "row";
  console.log(lit === built, built === "row", describe(lit), describe(built), typeof lit);
  const arr = ["a", "b", "a", "row", ""];
  console.log(arr.map((x) => describe(x)).join(" "));
  const f = () => "from a closure";
  console.log(f(), f() === f());
  const src = { k: "row", n: 1, e: "" };
  const copy = { ...src };
  console.log(JSON.stringify(copy), JSON.stringify({ a: "x", b: ["row", "x"] }));
  const ch = channel();
  const t = (async () => {
    const got = [];
    for (let j = 0; j < 3; j++) {
      const v = await ch.receive();
      got.push(describe(v));
    }
    return got.join(" ");
  })();
  await ch.send("row");
  await ch.send("x");
  await ch.send("row");
  console.log(await t);
}

main();
