import { component, signal } from "ui";
import { Basket } from "shared";

const Dot = component<{ at: number }>((props) => () => <circle cx={`${props.at}`} cy="5" r="4" />);

/** `Basket` has no tag of its own: ../../terminal shows the same one in a terminal. */
export const Shared = component(() => {
  const dots = signal(2);
  return () => (
    <main>
      <Basket
        names={["milk", "bread & <butter>"]}
        head={(rows, add, turn) => (
          <h1>
            {rows} things <button id="add" onClick={() => add()}>add</button> <button id="turn" onClick={() => turn()}>turn</button>
          </h1>
        )}
        row={(name, count, more, drop) => (
          <p class="row">
            {count} {name} <button class="more" onClick={() => more()}>+</button> <button class="drop" onClick={() => drop()}>x</button>
          </p>
        )}
      >
        <em>That is all</em>
      </Basket>
      <svg width="100" height="10">
        {Array.from({ length: dots.value }, (_, i) => <Dot key={i} at={5 + i * 10} />)}
      </svg>
      <button id="dot" onClick={() => { dots.value += 1; }}>dot</button>
    </main>
  );
});
