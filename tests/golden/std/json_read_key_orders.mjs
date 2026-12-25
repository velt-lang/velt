// Node twin of json_read_key_orders.velt.

const names = ["a", "b", "c", "d"];

function member(key, at) {
  if (key == 0) {
    return `"a":${at}.5`;
  }
  if (key == 1) {
    return `"b":"s${at}"`;
  }
  return key == 2 ? `"c":${at % 2 == 0}` : `"d":${at % 2 == 0 ? "null" : `${at}`}`;
}

function small() {
  let read = 0;
  let sum = 0;
  for (let text = 0; text < 625; text++) {
    const members = [];
    const keys = [];
    let rest = text;
    while (members.length < 4 && rest % 5 != 4) {
      members.push(member(rest % 5, members.length));
      keys.push(rest % 5);
      rest = Math.floor(rest / 5);
    }
    if (!keys.includes(0) || !keys.includes(1)) {
      continue;
    }
    const doc = `{${members.join(",")}}`;
    const v = JSON.parse(doc);
    const back = JSON.stringify(v);
    const listed = Object.keys(v).join("");
    read++;
    for (let i = 0; i < back.length; i++) {
      sum = (sum * 31 + back.charCodeAt(i)) % 1000003;
    }
    for (let i = 0; i < listed.length; i++) {
      sum = (sum * 31 + listed.charCodeAt(i)) % 1000003;
    }
    if (text % 41 == 0) {
      console.log(doc, back, listed);
    }
  }
  console.log(names.length, read, sum);
}

function wide(first, step) {
  const members = [];
  for (let i = 0; i < 15; i++) {
    const f = (first + i * step) % 15;
    members.push(`"f${f}":${f}`);
  }
  members.push(`"f7":77`);
  const v = JSON.parse(`{${members.join(",")}}`);
  console.log(JSON.stringify(v));
}

small();
wide(0, 1);
wide(14, 14);
wide(7, 1);
wide(3, 4);
