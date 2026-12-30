// What the agent's steps need to know of the page. Answers with plain values only.
(() => {
  const TOUCHED =
    "a[href],button,input:not([type=hidden]),select,textarea,summary,[contenteditable=''],[contenteditable=true],[tabindex]:not([tabindex='-1'])," +
    "[role=button],[role=link],[role=checkbox],[role=radio],[role=switch],[role=tab],[role=option],[role=menuitem],[role=combobox],[role=textbox]";
  const plain = (text) => (text ?? "").replace(/\s+/g, " ").trim();
  function* all(root, selector) {
    for (const element of root.querySelectorAll("*")) {
      if (element.matches(selector)) yield element;
      if (element.shadowRoot) yield* all(element.shadowRoot, selector);
    }
  }
  const shown = (element) => {
    const { width, height } = element.getBoundingClientRect();
    return width > 0 && height > 0 && getComputedStyle(element).visibility !== "hidden";
  };
  const isButton = (element) => element.matches("input[type=submit],input[type=button],input[type=reset]");
  const named = (element) => {
    const by = element.getAttribute("aria-labelledby");
    const parts = by ? by.split(/\s+/).map((id) => element.getRootNode().getElementById?.(id)?.textContent) : [];
    const found = [
      parts.join(" "),
      element.getAttribute("aria-label"),
      [...(element.labels ?? [])].map((label) => label.textContent).join(" "),
      isButton(element) ? element.value : "",
      element.matches("input,select,textarea") ? "" : element.innerText,
      element.getAttribute("placeholder"),
      element.getAttribute("title"),
      element.querySelector?.("img[alt]")?.alt,
      element.getAttribute("name"),
    ];
    return found.map(plain).find(Boolean) ?? "";
  };
  const kind = (element) => {
    const role = element.getAttribute("role");
    if (role) return role;
    if (element.matches("a")) return "link";
    if (element.matches("select")) return "select";
    if (element.matches("input[type=checkbox],input[type=radio]")) return element.type;
    if (element.matches("button,summary") || isButton(element)) return "button";
    if (element.matches("input[type=file]")) return "file";
    if (element.matches("input,textarea") || element.isContentEditable) return "textbox";
    return "element";
  };
  const state = (element) => {
    if (element.disabled) return " (disabled)";
    if (element.matches("input[type=checkbox],input[type=radio]")) return element.checked ? " (checked)" : "";
    if (element.matches("input[type=file]")) return element.files.length > 0 ? ` = ${JSON.stringify([...element.files].map((file) => file.name))}` : "";
    if (element.matches("input[type=password]")) return element.value ? " (filled)" : "";
    if (element.matches("select")) return ` = ${JSON.stringify(plain(element.selectedOptions[0]?.textContent))}`;
    if (element.matches("input,textarea") && !isButton(element) && element.value) return ` = ${JSON.stringify(element.value.slice(0, 80))}`;
    return "";
  };

  function find(target) {
    if (target.startsWith("css=")) {
      const matching = [...all(document, target.slice(4))].filter(shown);
      return matching.length > 0 ? { element: matching[0] } : { problem: "missing" };
    }
    const wanted = plain(target).toLowerCase();
    const touched = [...all(document, TOUCHED)].filter(shown);
    const fits = (test) => touched.filter((element) => test(named(element).toLowerCase()));
    let matching = fits((name) => name === wanted);
    if (matching.length === 0) matching = fits((name) => name.includes(wanted));
    // Any other text may be clicked as well: the innermost element that has it.
    if (matching.length === 0) {
      const texts = [...all(document, "body *")].filter((element) => shown(element) && plain(element.innerText).toLowerCase() === wanted);
      matching = texts.filter((element) => !texts.some((other) => other !== element && element.contains(other)));
    }
    if (matching.length === 0) return { problem: "missing" };
    return matching.length > 1 ? { problem: "several", count: matching.length } : { element: matching[0] };
  }

  return {
    /** Where to click `target`, or why that is not possible now. */
    place(target) {
      const { element, ...problem } = find(target);
      if (!element) return problem;
      if (element.disabled) return { problem: "disabled" };
      element.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
      const { left, top, width, height } = element.getBoundingClientRect();
      const [x, y] = [left + width / 2, top + height / 2];
      let hit = document.elementFromPoint(x, y);
      while (hit?.shadowRoot?.elementFromPoint(x, y) && hit.shadowRoot.elementFromPoint(x, y) !== hit) hit = hit.shadowRoot.elementFromPoint(x, y);
      const labels = [...(element.labels ?? [])];
      if (hit && hit !== element && !element.contains(hit) && !hit.contains(element) && !labels.some((label) => label.contains(hit)))
        return { problem: "covered", by: plain(hit.innerText).slice(0, 60) || hit.tagName.toLowerCase() };
      return { x, y };
    },
    /** The field of `target` that takes files; pages hide it behind a button of their own. */
    files(target) {
      const field = "input[type=file]";
      const css = target.startsWith("css=") ? [...all(document, target.slice(4))][0] : undefined;
      const element = css ?? find(target).element;
      const near = element && (element.matches(field) ? element : (element.control ?? element.querySelector(field) ?? element.closest("label")?.control));
      if (near?.matches(field)) return near;
      const every = [...all(document, field)];
      const wanted = plain(target).toLowerCase();
      const by = every.filter((input) => named(input).toLowerCase().includes(wanted));
      if (by.length === 1) return by[0];
      return element && every.length === 1 ? every[0] : null;
    },
    /** Makes `target` ready to be typed into; what it holds is selected. */
    enter(target) {
      const { element, ...problem } = find(target);
      if (!element) return problem;
      if (element.disabled || element.readOnly) return { problem: "disabled" };
      if (!element.matches("input,textarea") && !element.isContentEditable) return { problem: "not-text" };
      element.scrollIntoView({ block: "center", behavior: "instant" });
      element.focus();
      // These take a value of their own form only (`2026-01-31`), not what is typed.
      if (element.matches("input[type=date],input[type=time],input[type=datetime-local],input[type=month],input[type=week],input[type=color],input[type=range]")) return { typed: false };
      if (element.select) element.select();
      else getSelection().selectAllChildren(element);
      return { typed: true };
    },
    set(target, value) {
      const { element, ...problem } = find(target);
      if (!element) return problem;
      const own = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(element), "value");
      own.set.call(element, value);
      if (element.value !== value) return { problem: "value" };
      element.dispatchEvent(new Event("input", { bubbles: true }));
      element.dispatchEvent(new Event("change", { bubbles: true }));
      return {};
    },
    choose(target, option) {
      const { element, ...problem } = find(target);
      if (!element) return problem;
      if (!element.matches("select")) return { problem: "not-select" };
      if (element.disabled) return { problem: "disabled" };
      const wanted = [...element.options].find((o) => plain(o.textContent) === plain(option) || o.value === option);
      if (!wanted) return { problem: "value", options: [...element.options].map((o) => plain(o.textContent)).slice(0, 30) };
      element.focus();
      wanted.selected = true;
      element.dispatchEvent(new Event("input", { bubbles: true }));
      element.dispatchEvent(new Event("change", { bubbles: true }));
      return {};
    },
    /** What can be acted on, a line each. */
    list() {
      const lines = [...all(document, TOUCHED)].filter(shown).map((element) => `${kind(element)} ${JSON.stringify(named(element).slice(0, 80))}${state(element)}`);
      return { lines: lines.slice(0, 60), more: Math.max(0, lines.length - 60) };
    },
  };
})()
