// Elements to HTML text, enough to see what JSX compiled to.
export function render(node: any): string {
  if (node === null || node === undefined || node === false || node === true) return "";
  if (Array.isArray(node)) return node.map(render).join("");
  if (typeof node !== "object") return String(node);
  if (typeof node.type === "function") return render(node.type(node.props));
  const { children, ...rest } = node.props ?? {};
  if (typeof node.type === "symbol") return render(children);
  const attrs = Object.entries(rest).map(([k, v]) => " " + k + '="' + v + '"').join("");
  return "<" + node.type + attrs + ">" + render(children) + "</" + node.type + ">";
}
