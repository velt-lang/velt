import { component, For, signal } from "ui";
import { api } from "../api";
import { router } from "../router";

/** A form that adds a book and shows what the server says is wrong with it. */
export function NewBook() {
  return component((cx) => {
    const server = cx.use(api);
    const here = cx.use(router);
    const title = signal("");
    const author = signal("");
    const year = signal("");
    const busy = signal(false);
    const errors = signal<string[]>([]);
    cx.title = "New book";

    const add = async () => {
      busy.value = true;
      const answer = await server.add({ title: title.value, author: author.value, year: year.value });
      busy.value = false;
      if (Array.isArray(answer)) {
        errors.value = answer;
      } else {
        here.go(`/books/${answer.id}`);
      }
    };

    return (
      <section>
        <h1>New book</h1>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void add();
          }}
        >
          <p>
            <label>
              Title <input name="title" model={title} />
            </label>
          </p>
          <p>
            <label>
              Author <input name="author" model={author} />
            </label>
          </p>
          <p>
            <label>
              Year <input name="year" model={year} />
            </label>
          </p>
          <button type="submit" disabled={busy}>
            Add
          </button>
        </form>
        <ul class="error">
          <For each={errors} by={(e) => e}>
            {(e) => <li>{e}</li>}
          </For>
        </ul>
      </section>
    );
  });
}
