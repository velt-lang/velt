async function resolveP() {
  return { id: 7 };
}

function principal() {
  return resolveP();
}

principal().then((p) => console.log(p?.id));
