// The options a combobox lists for what is typed; kept apart from the component so it can be
// tested.

export interface ComboboxOption {
  value: string;
  /** Shown instead of the value. */
  label?: string | undefined;
  /** Muted text after the label, such as where the option comes from. */
  detail?: string | undefined;
}

/** The options whose value, label or detail holds `text`, ignoring case. */
export function filterOptions(
  options: readonly ComboboxOption[],
  text: string,
): ComboboxOption[] {
  const wanted = text.trim().toLowerCase();
  if (!wanted) return [...options];
  return options.filter((option) =>
    [option.value, option.label, option.detail].some((part) =>
      part?.toLowerCase().includes(wanted),
    ),
  );
}
