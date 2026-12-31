import { component, ErrorScope, Portal, signal, type Child } from "ui";

/** A dialog at the end of the body, that keeps what it is given alive. */
const Dialog = component<{ title: string; close: () => void; children: Child }>((props) => () => (
  <Portal>
    <div class="dialog">
      <h2>{props.title}</h2>
      {props.children}
      <button id="close" onClick={() => props.close()}>Close</button>
    </div>
  </Portal>
));

/** Fails while it is made, or later, when it is asked for more than it has. */
const Shelf = component<{ books: string[]; at: number }>((props) => {
  if (props.books.length === 0) {
    throw new Error("an empty shelf");
  }
  return () => {
    if (props.at >= props.books.length) {
      throw new Error(`no book ${props.at}`);
    }
    return <p class="book">{props.books[props.at]}</p>;
  };
});

export const Dialogs = component(() => {
  const open = signal(false);
  const n = signal(0);
  const at = signal(0);
  return () => (
    <main>
      <button id="open" onClick={() => { open.value = true; }}>Open</button>
      {open.value && (
        <Dialog title="Hello" close={() => { open.value = false; }}>
          <button id="count" onClick={() => { n.value += 1; }}>{n.value}</button>
        </Dialog>
      )}
      <ErrorScope fallback={(message) => <p class="failed">{message}</p>}>
        <section>
          before <Shelf books={[]} at={0} />
        </section>
      </ErrorScope>
      <ErrorScope fallback={(message, retry) => <p class="late">{message} <button id="retry" onClick={() => { at.value = 0; retry(); }}>Again</button></p>}>
        <Shelf books={["Solaris", "Kindred"]} at={at.value} />
      </ErrorScope>
      <button id="next" onClick={() => { at.value += 1; }}>Next</button>
      <footer>end</footer>
    </main>
  );
});
