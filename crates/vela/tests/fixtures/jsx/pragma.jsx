/** @jsxRuntime classic */
/** @jsx make */
function make(type, props, ...children) {
  return type + "/" + children.join("");
}
<b>{"x"}y</b>;
