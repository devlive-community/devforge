// The rows of the licences and packages pages, made from what the plugin's code answers.

/** Dependencies by licence, the most used first; those that name none come first of all. */
export function licenceGroups(items, filter, t, open) {
  const wanted = filter.trim().toLowerCase();
  const groups = new Map();
  for (const item of items) {
    const licence = item.licences.join(", ");
    if (wanted && !`${item.name} ${licence}`.toLowerCase().includes(wanted)) continue;
    if (!groups.has(licence)) groups.set(licence, []);
    groups.get(licence).push(item);
  }
  const sorted = [...groups].sort(([a, one], [b, two]) => (a === "" ? -1 : b === "" ? 1 : two.length - one.length || a.localeCompare(b)));
  return sorted.map(([licence, members]) => ({
    id: `licence:${licence}`,
    level: 1,
    bold: true,
    text: licence || t("licences.unknown"),
    detail: String(members.length),
    children: members.map((item) => ({
      id: `${licence}|${item.kind}:${item.name}@${item.version}`,
      level: 2,
      text: item.name,
      title: item.file || t("licences.notHere"),
      detail: item.version,
      onOpen: item.file ? () => open(item.file) : undefined,
    })),
  }));
}

/** The row of a use, opening to the lines it is on. */
function useRow(id, level, text, one, places, show) {
  return {
    id,
    level,
    text,
    detail: String(one.count),
    use: [one.from, one.to],
    children: (places(one.from, one.to) || []).map((place, at) => ({
      id: `${id}|${at}`,
      level: level + 1,
      text: place.path.split(/[\\/]/).pop(),
      title: place.path,
      detail: `${place.text} : ${place.line + 1}`,
      onOpen: () => show(place),
    })),
  };
}

/** The circles, each opening to the uses it is made of. */
export function cyclesOf({ cycles, uses }, t, places, show) {
  return cycles.map((members) => {
    const inside = new Set(members);
    const id = `cycle:${members.join(",")}`;
    return {
      id,
      level: 1,
      bold: true,
      text: `${t("packages.cycle", { count: members.length })}: ${members.join(", ")}`,
      detail: "",
      children: uses.filter((one) => inside.has(one.from) && inside.has(one.to)).map((one) => useRow(`${id}|${one.from}>${one.to}`, 2, `${one.from} → ${one.to}`, one, places, show)),
    };
  });
}

/** The packages, each opening to those it uses. */
export function packageGroups({ packages, uses }, t, places, show) {
  return packages.map(({ name, files }) => {
    const own = uses.filter((one) => one.from === name);
    return {
      id: `package:${name}`,
      level: 1,
      text: name,
      detail: t("packages.files", { count: files }),
      children: own.length > 0 ? own.map((one) => useRow(`package:${name}>${one.to}`, 2, `→ ${one.to}`, one, places, show)) : undefined,
    };
  });
}
