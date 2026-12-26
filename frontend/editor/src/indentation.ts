// How a file is indented already, which the editor goes on with.

/** The lines looked at: a file does not change its mind further down. */
const LINES = 1000;

/** Whether more lines of `text` start with a tab than with spaces. */
export function indentedWithTabs(text: string): boolean {
  let tabs = 0;
  let spaces = 0;
  let at = 0;
  for (let line = 0; line < LINES && at <= text.length; line += 1) {
    if (text[at] === "\t") tabs += 1;
    // One space alone is the ` *` of a comment.
    else if (text[at] === " " && text[at + 1] === " ") spaces += 1;
    const end = text.indexOf("\n", at);
    if (end < 0) break;
    at = end + 1;
  }
  return tabs > spaces;
}
