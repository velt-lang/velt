// Node twin of closure_capture_changed_foreach.velt.
function main() {
  const grid = [[1], [2, 3]];
  grid.forEach((row) => {
    row.push(grid.length);
  });
  console.log(grid);
  const rows = [[], [], []];
  rows.forEach((row, i) => {
    row.push(i, rows.length, rows[0].length);
  });
  console.log(rows);
}

main();
