// What Code > Generate lists: a generator's actions, then the members to choose for one.

/** Something to choose for an action: a field to initialize, a method to override. */
export interface GenerateMember {
  id: string;
  label: string;
  detail?: string;
  /** What it is listed under, such as the class declaring it. */
  group?: string;
  selected?: boolean;
}

/** What a generator can generate; `members` to choose from, or none to run it at once. */
export interface GenerateAction {
  id: string;
  /** A message of the generator's plugin. */
  title: string;
  members?: GenerateMember[];
}

export type MemberRow = { kind: "group"; label: string } | { kind: "member"; member: GenerateMember };

/** The members under their groups, in the order the groups first come; ungrouped first. */
export function memberRows(members: GenerateMember[]): MemberRow[] {
  const groups = new Map<string, GenerateMember[]>();
  const rows: MemberRow[] = [];
  for (const member of members) {
    if (member.group === undefined) {
      rows.push({ kind: "member", member });
      continue;
    }
    const list = groups.get(member.group);
    if (list) list.push(member);
    else groups.set(member.group, [member]);
  }
  for (const [label, list] of groups) {
    rows.push({ kind: "group", label });
    for (const member of list) rows.push({ kind: "member", member });
  }
  return rows;
}

/** The ids chosen to begin with. */
export function initialSelection(members: GenerateMember[]): Set<string> {
  return new Set(members.filter((member) => member.selected).map((member) => member.id));
}

/** Whether all, none or some of `members` are chosen. */
export function allState(selected: ReadonlySet<string>, members: GenerateMember[]): boolean | "mixed" {
  const count = members.filter((member) => selected.has(member.id)).length;
  return count === 0 ? false : count === members.length ? true : "mixed";
}

/** The chosen ids in the order the members are listed. */
export function chosenIds(selected: ReadonlySet<string>, rows: MemberRow[]): string[] {
  return rows.flatMap((row) => (row.kind === "member" && selected.has(row.member.id) ? [row.member.id] : []));
}
