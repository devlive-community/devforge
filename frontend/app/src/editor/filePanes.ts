/** The place of a file a plugin's own editor shows, in the page. */
export const FILE_PANE = "[data-file-pane]";

/**
 * The fields that undo what was typed in them themselves. One a plugin's editor marks with
 * `data-undo="file"` only takes the keys: undoing there is undoing in the file.
 */
export const OWN_UNDO = 'input:not([data-undo="file"]), textarea:not([data-undo="file"]), [contenteditable=true]';

/** Tells such a place to carry out the command in `detail`; prevented once it did. */
export const FILE_COMMAND = "devforge:file-command";
