import { component, ErrorScope } from "ui";
import { shelves } from "./shelves";

function firstOf(books: string[], name: string): string {
  if (books.length === 0) {
    throw new Error(`${name} is empty`);
  }
  return books[0];
}

/** The page waits for it, and what it shows may fail then. */
const Needed = component<{ name: string }>((props, cx) => {
  const { name } = props;
  const from = cx.use(shelves);
  const books = cx.load(name, () => from.read(name));
  return () => <p class="needed">{firstOf(books.value, name)}</p>;
});

/** The page is sent before it. */
const Later = component<{ name: string }>((props, cx) => {
  const { name } = props;
  const from = cx.use(shelves);
  const books = cx.loadLate(name, () => from.read(name));
  return () => (books.value === undefined ? <p class="wait">{name} …</p> : <p class="later">{firstOf(books.value, name)}</p>);
});

export const Loads = component(() => () => (
  <main>
    <ErrorScope fallback={(message, retry) => <p class="failed" id="a">{message} <button onClick={() => retry()}>Again</button></p>}>
      <h2>Needed</h2>
      <Needed name="empty-now" />
      <Needed name="beside" />
    </ErrorScope>
    <ErrorScope fallback={(message, retry) => <p class="failed" id="b">{message} <button onClick={() => retry()}>Again</button></p>}>
      <h2>Later</h2>
      <Later name="empty-soon" />
      <Later name="slower" />
    </ErrorScope>
    <ErrorScope fallback={(message) => <p class="failed" id="c">{message}</p>}>
      <Later name="good" />
    </ErrorScope>
    <footer>end</footer>
  </main>
));
