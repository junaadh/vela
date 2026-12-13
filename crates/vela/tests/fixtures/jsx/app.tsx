import { render } from "./render";
import { Button } from "./Button";

interface Props { name: string; items: number[] }
function List({ name, items }: Props) {
  return (
    <ul class={name}>
      {items.map((n) => <li key={n}>{n * 2}</li>)}
    </ul>
  );
}
const tree = (
  <>
    <h1 title="t">Hello, {"vela"}!</h1>
    <List name="nums" items={[1, 2, 3]} />
    <Button label="go" type="submit" />
    {false && <p>hidden</p>}
  </>
);
const keys = List({ name: "x", items: [7, 8] }).props.children.map((li: any) => li.key);
render(tree) + " " + keys.join();
