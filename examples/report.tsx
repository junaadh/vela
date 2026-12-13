// The ledger as text, written as JSX. The pragmas pick the classic runtime with this
// file's own `h`, so no React is needed: elements are strings, components functions.
/** @jsxRuntime classic */
/** @jsx h */
/** @jsxFrag Fragment */

type Child = string | number | boolean | null | undefined | Child[];
type Component<P> = (props: P & { children?: Child[] }) => string;

function h<P>(type: Component<P> | typeof Fragment, props: P | null, ...children: Child[]): string {
  if (type === Fragment) {
    return text(children);
  }
  return type({ ...(props as P), children });
}

const Fragment = Symbol("Fragment");

function text(children: Child[]): string {
  return children
    .flat(Infinity as 1)
    .filter((child) => child !== null && child !== undefined && child !== false && child !== true)
    .join("");
}

export interface ClaimView {
  statement: string;
  holds: boolean;
  evidence: string;
}

function Line({ n, claim }: { n: number; claim: ClaimView }): string {
  return (
    <>
      {claim.holds ? "✓" : "✗"} {n}. {claim.statement}: {claim.evidence}
    </>
  );
}

export function Report({ claims, proven }: { claims: ClaimView[]; proven: boolean }): string {
  const held = claims.filter((claim) => claim.holds).length;
  const lines = claims.map((claim, i) => <Line n={i + 1} claim={claim} />);
  return [...lines, <>{held}/{claims.length} claims hold {proven ? "∎" : "not proven"}</>].join("\n");
}
