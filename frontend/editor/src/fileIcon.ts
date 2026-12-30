// The icon of a completion that names a file or a folder: the one the rest of the IDE draws it
// with, or a plain one.
import { type Completion, autocompletion } from "@codemirror/autocomplete";
import { EditorView } from "@codemirror/view";

/** The picture of the file or folder called `name`, as the address of an image; null: none. */
export type FilePicture = (name: string, folder: boolean) => string | null;

const PLAIN = {
  file: ["M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z", "M14 2v5h6"],
  folder: ["M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"],
};

/** The name of what a completion of `type` stands for: `maps` of `web/maps/`; null: no file. */
export function fileNamed(completion: Pick<Completion, "label" | "displayLabel" | "type">): string | null {
  if (completion.type !== "file" && completion.type !== "folder") return null;
  const path = (completion.displayLabel ?? completion.label).replace(/[/\\]+$/, "");
  return path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1);
}

function plain(kind: "file" | "folder"): SVGElement {
  const space = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(space, "svg");
  const looks = { viewBox: "0 0 24 24", width: "14", height: "14", fill: "none", stroke: "currentColor", "stroke-width": "1.75", "stroke-linejoin": "round" };
  for (const [name, value] of Object.entries(looks)) svg.setAttribute(name, value);
  for (const d of PLAIN[kind]) svg.appendChild(document.createElementNS(space, "path")).setAttribute("d", d);
  return svg;
}

/** Where the completion list draws its icons; ours take the place of its own. */
const POSITION = 20;

export function fileIcons(picture: FilePicture | undefined): NonNullable<NonNullable<Parameters<typeof autocompletion>[0]>["addToOptions"]> {
  return [
    {
      position: POSITION,
      render(completion) {
        const name = fileNamed(completion);
        if (name === null) return null;
        const kind = completion.type === "folder" ? "folder" : "file";
        const icon = document.createElement("span");
        icon.className = `cm-df-fileIcon cm-df-fileIcon-${kind}`;
        icon.setAttribute("aria-hidden", "true");
        const source = picture?.(name, kind === "folder");
        if (source) {
          const image = document.createElement("img");
          Object.assign(image, { src: source, alt: "", width: 16, height: 16, draggable: false });
          icon.append(image);
        } else {
          icon.append(plain(kind));
        }
        return icon;
      },
    },
  ];
}

export const fileIconTheme = EditorView.baseTheme({
  // More exact than the rule of the list itself.
  ".cm-completionIcon.cm-completionIcon-file, .cm-completionIcon.cm-completionIcon-folder": { display: "none" },
  ".cm-df-fileIcon": {
    display: "inline-flex",
    alignItems: "center",
    justifyContent: "center",
    width: "16px",
    height: "16px",
    marginRight: "6px",
    verticalAlign: "text-bottom",
    color: "var(--df-fg-muted)",
  },
  ".cm-df-fileIcon-folder": { color: "var(--df-primary)" },
});
