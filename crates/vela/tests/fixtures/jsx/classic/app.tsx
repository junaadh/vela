function h(type: unknown, props: unknown, ...children: unknown[]) {
  return [typeof type === "string" ? type : String(type), JSON.stringify(props), children.length].join(":");
}
const Frag = "frag";
[<a href="x">1{2}</a>, <>z</>].join(" ");
