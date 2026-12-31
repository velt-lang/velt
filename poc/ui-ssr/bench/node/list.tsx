// The app's list page as a sigx app (sigx 1.1.4): the same markup, the data loaded by useData and
// sent for the browser. usage: node list.mjs html | time <n>
import { component, defineApp, defineInjectable, signal, useData, computed } from "sigx";
import { renderToString } from "@sigx/server-renderer/server";
import { bookRows, type Book } from "../velt/src/data";

const useRouter = defineInjectable<{ go(path: string): void }>("Router");
const useLikes = defineInjectable<{ count: number }>("Likes");
export const books = bookRows(100, 0);

const Link = component<{ to: string }>(({ props, slots }) => {
  const router = useRouter();
  return () => (
    <a href={props.to} onClick={(e: any) => { e.preventDefault(); router.go(props.to); }}>{slots.default?.()}</a>
  );
});

const Row = component<{ book: Book }>(({ props, signal }) => {
  const likes = useLikes();
  const own = signal({ count: props.book.likes });
  const like = () => { own.count += 1; likes.count += 1; };
  return () => (
    <li class="book">
      <Link to={`/books/${props.book.id}`}>{props.book.title}</Link>
      <span class="author">{props.book.author}, {String(props.book.year)}</span>
      <button class="like" onClick={like}>♥ {String(own.count)}</button>
    </li>
  );
});

const BookList = component(({ signal }) => {
  const list = useData("books", async () => books);
  const filter = signal({ text: "" });
  const shown = computed(() => {
    const q = filter.text.toLowerCase();
    return (list.value ?? []).filter((b: Book) => `${b.title} ${b.author}`.toLowerCase().includes(q));
  });
  return () => (
    <section>
      <h1>Books</h1>
      {list.match({
        pending: () => <p>Loading</p>,
        error: () => <p>Error</p>,
        ready: (all: Book[]) => (
          <>
            <p>
              <input class="filter" placeholder="Filter by title or author" value={filter.text} onInput={(e: any) => { filter.text = e.target.value; }} />
              <span class="count">{String(shown.value.length)} of {String(all.length)}</span>
            </p>
            <ul class="books">{shown.value.map((b: Book) => <Row key={b.id} book={b} />)}</ul>
          </>
        ),
      })}
    </section>
  );
});

const App = component(() => {
  const likes = useLikes();
  return () => (
    <>
      <header>
        <strong>Books on Velt</strong>
        <nav><Link to="/books">Books</Link><Link to="/books/new">Add a book</Link></nav>
        <span class="liked">Likes this visit: {String(likes.count)}</span>
      </header>
      <main><BookList /></main>
    </>
  );
});

export function render(): Promise<string> {
  const app = defineApp(<App />);
  app.defineProvide(useRouter, () => ({ go() {} }));
  app.defineProvide(useLikes, () => signal({ count: 0 }));
  return renderToString(app);
}

/** With the data as JSON for the browser, as the POC and the page by hand write it. */
export async function page(): Promise<string> {
  return `${await render()}<script>__ui={data:{}}</script><script>Object.assign(__ui.data,{"books":${JSON.stringify(books).replaceAll("<", "\\u003c")}});</script>`;
}

const [mode, count] = process.argv.slice(2);
if (mode === "html") {
  process.stdout.write(await page());
} else if (mode === "time") {
  const n = Number(count);
  for (let i = 0; i < n / 2; i++) await page();
  const times: number[] = [];
  for (let i = 0; i < n; i++) {
    const t = performance.now();
    await page();
    times.push(performance.now() - t);
  }
  times.sort((a, b) => a - b);
  console.log(`sigx-node list median ${times[Math.trunc(n / 2)].toFixed(4)} best ${times[0].toFixed(4)} ms`);
}
