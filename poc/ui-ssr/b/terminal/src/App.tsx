import { Basket } from "shared";

export function App() {
  return (
    <box>
      <Basket
        names={["milk", "bread"]}
        head={(rows, add, turn) => (
          <row>
            <text bold>{rows} things</text>
            <button onPress={add}>add</button>
            <button onPress={turn}>turn</button>
          </row>
        )}
        row={(name, count, more, drop) => (
          <row>
            <text>
              {count} {name}
            </text>
            <button onPress={more}>+</button>
            <button onPress={drop}>x</button>
          </row>
        )}
      >
        <text>Tab and Enter</text>
      </Basket>
    </box>
  );
}
