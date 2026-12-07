// A UI module: the host passes the SDK (its React and components); the default export returns
// the component to mount. No build step and nothing bundled. Styling uses the host's components
// and its design variables (`var(--df-…)`), never colors of its own.

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;

  function Boom() {
    throw new Error("The sample panel failed on purpose.");
  }

  return function CounterPanel() {
    const [count, setCount] = React.useState(0);
    const [broken, setBroken] = React.useState(false);
    if (broken) return h(Boom);
    return h(
      "div",
      { style: { display: "flex", flex: 1, flexDirection: "column", alignItems: "center", justifyContent: "center", gap: 12, padding: 16 } },
      h("p", { style: { fontSize: 13, color: "var(--df-fg-muted)" } }, sdk.t("counter.value", { count })),
      h(
        "div",
        { style: { display: "flex", gap: 8 } },
        h(ui.Button, { variant: "primary", onClick: () => setCount((n) => n + 1) }, sdk.t("counter.add")),
        h(ui.Button, { variant: "outline", onClick: () => setBroken(true) }, sdk.t("counter.break")),
      ),
    );
  };
}
