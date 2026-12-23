// Twin of record_shaped_borrow.velt.
function values(r) {
  return Object.values(r).length;
}

function main() {
  const one = { a: 1, b: 2, c: 3 };
  console.log(JSON.stringify(one));
  let text = 0;
  let total = 0;
  for (let i = 0; i < 40; i++) {
    const props = { id: i, class: "row", title: "t", selected: false };
    props.selected = (i & 1) == 0;
    if ((i & 15) == 0) {
      text += JSON.stringify(props).length;
    }
    total += values(props);
  }
  console.log(text, total);
  const nums = { x: 1, y: 2, z: 3 };
  console.log(Object.entries(nums).length, JSON.stringify(nums));
}

main();
