// 50,000 requests that join two cached loads (`Promise.all` of calls that await calls which do not
// suspend) and serialize the answer: what those steps weigh in a handler (#4194).

const users = new Map();
const posts = new Map();

async function loadUser(id) {
  const hit = users.get(id);
  if (hit != null) {
    return hit;
  }
  await Promise.resolve(0);
  const u = { id, name: `user ${id}`, email: `user${id}@example.com` };
  users.set(id, u);
  return u;
}

async function loadPosts(id) {
  const hit = posts.get(id);
  if (hit != null) {
    return hit;
  }
  await Promise.resolve(0);
  const ps = [];
  for (let i = 0; i < 5; i++) {
    ps.push({ id: i, title: `post ${i} of ${id}`, tags: ["a", "b"] });
  }
  posts.set(id, ps);
  return ps;
}

async function userView(id) {
  const u = await loadUser(id);
  return JSON.stringify(u);
}

async function postsView(id) {
  const ps = await loadPosts(id);
  return JSON.stringify(ps);
}

async function handle(id) {
  const [u, p] = await Promise.all([userView(id), postsView(id)]);
  return `{"user":${u},"posts":${p}}`;
}

async function main() {
  let n = 0;
  for (let i = 0; i < 50000; i++) {
    const body = await handle(i % 100);
    n += body.length;
  }
  console.log(n);
}

main();
