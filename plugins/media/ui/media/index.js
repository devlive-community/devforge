// The player of sound and video files. A UI module: the host passes its React and components, and
// the file, whose bytes are read in parts. What can be played is up to the system.

import { kindOf, lasting, sizeOf } from "./kinds.js";

const PART = 1024 * 1024;
/** Read at once, so that a large file is not one part after the other. */
const TOGETHER = 4;
/** The largest file played: all of it is kept in memory. */
const MOST = 512 * 1024 * 1024;
const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 2];

export default function define(sdk) {
  const { React, ui } = sdk;
  const h = React.createElement;
  const { useEffect, useRef, useState } = React;
  const LINE = "1px solid var(--df-border)";

  async function load(file, live, onRead) {
    if (file.size > MOST) throw new Error(sdk.t("media.large", { size: sizeOf(MOST) }));
    const parts = new Array(Math.ceil(file.size / PART));
    let next = 0;
    let read = 0;
    const reader = async () => {
      while (next < parts.length && live()) {
        const index = (next += 1) - 1;
        parts[index] = await file.bytes(index * PART, Math.min(PART, file.size - index * PART));
        read += parts[index].length;
        if (live()) onRead(read);
      }
    };
    await Promise.all(Array.from({ length: TOGETHER }, reader));
    return new Blob(parts, { type: kindOf(file.name) });
  }

  function Player({ url, file, kept }) {
    const media = useRef(null);
    const [about, setAbout] = useState(null);
    const [failed, setFailed] = useState(false);
    const [speed, setSpeed] = useState(kept.speed ?? 1);
    const [again, setAgain] = useState(kept.again ?? false);
    Object.assign(kept, { speed, again });
    const sound = kindOf(file.name).startsWith("audio/");
    useEffect(() => {
      if (media.current) media.current.playbackRate = speed;
    }, [speed, about]);
    const picture = async () => {
      const { videoWidth: width, videoHeight: height } = media.current;
      const canvas = document.createElement("canvas");
      const share = Math.min(1, 1568 / Math.max(width, height));
      Object.assign(canvas, { width: Math.round(width * share), height: Math.round(height * share) });
      canvas.getContext("2d").drawImage(media.current, 0, 0, canvas.width, canvas.height);
      const blob = await new Promise((done) => canvas.toBlob(done, "image/png"));
      const name = `${file.name} ${lasting(media.current.currentTime).replaceAll(":", ".")}.png`;
      if (!blob || !sdk.ai.toAgent({ files: [new File([blob], name, { type: "image/png" })] })) ui.toast({ title: sdk.t("media.noAgent"), tone: "warning" });
    };
    if (failed) return h(Centered, null, h(ui.Empty, { title: sdk.t("media.unplayable"), description: sdk.t("media.unplayable.hint") }));
    const seen = about?.width > 0;
    return h("div", { style: { display: "flex", flexDirection: "column", flex: 1, minHeight: 0, fontSize: 12, color: "var(--df-fg)" } },
      h("div", { role: "toolbar", "aria-label": sdk.t("media.toolbar"), style: { display: "flex", flexWrap: "wrap", alignItems: "center", gap: 8, padding: "6px 12px", borderBottom: LINE } },
        h("span", { role: "status", style: { color: "var(--df-fg-muted)" } }, [
          about && Number.isFinite(about.length) ? lasting(about.length) : null, seen ? `${about.width} × ${about.height}` : null, sizeOf(file.size),
        ].filter(Boolean).join(" · ")),
        h("span", { style: { flex: 1 } }),
        h("div", { style: { width: 90 } }, h(ui.Select, { size: "sm", value: speed, "aria-label": sdk.t("media.speed"), options: SPEEDS.map((value) => ({ value, label: `${value}×` })), onValueChange: setSpeed })),
        h(ui.Checkbox, { checked: again, onCheckedChange: setAgain, label: sdk.t("media.again") }),
        seen && sdk.ai?.toAgent ? h(ui.Button, { size: "sm", variant: "secondary", onClick: () => void picture() }, sdk.t("media.ask")) : null),
      h("div", { style: { display: "flex", flex: 1, minHeight: 0, alignItems: "center", justifyContent: "center", padding: 16 } },
        // A video element plays sound too, and shows the picture of an .ogg or .mp4 that has one.
        h(sound ? "audio" : "video", {
          ref: media, src: url, controls: true, loop: again, preload: "auto", playsInline: true, "aria-label": file.name,
          onLoadedMetadata: ({ currentTarget: now }) => {
            if (kept.at && kept.at < now.duration) now.currentTime = kept.at;
            setAbout({ length: now.duration, width: now.videoWidth ?? 0, height: now.videoHeight ?? 0 });
          },
          onDurationChange: ({ currentTarget: now }) => setAbout((old) => old && { ...old, length: now.duration }),
          onTimeUpdate: ({ currentTarget: now }) => { kept.at = now.currentTime; },
          onError: () => setFailed(true),
          style: sound ? { width: "min(560px, 100%)" } : { maxWidth: "100%", maxHeight: "100%", outline: "none" },
        })));
  }

  const Centered = ({ children }) => h("div", { style: { display: "flex", flex: 1, alignItems: "center", justifyContent: "center", padding: 24, fontSize: 12 } }, children);

  return function Viewer({ file }) {
    const [url, setUrl] = useState(null);
    const [read, setRead] = useState(0);
    const [problem, setProblem] = useState(null);
    const [attempt, setAttempt] = useState(0);
    /** Where the user is, while the tab is open. */
    const kept = useRef({}).current;
    useEffect(() => {
      let live = true;
      let made = null;
      setProblem(null);
      setRead(0);
      load(file, () => live, setRead).then((blob) => {
        if (live) setUrl((made = URL.createObjectURL(blob)));
      }, (reason) => {
        if (live) setProblem(reason?.message ?? String(reason));
      });
      return () => {
        live = false;
        setUrl(null);
        if (made) URL.revokeObjectURL(made);
      };
    }, [file, attempt]);
    if (problem) return h(Centered, null, h(ui.Empty, { title: problem, action: h(ui.Button, { onClick: () => setAttempt((n) => n + 1) }, sdk.t("media.retry")) }));
    if (url) return h(Player, { key: url, url, file, kept });
    return h(Centered, null, h("div", { style: { display: "flex", gap: 8, alignItems: "center" } }, h(ui.Spinner, { label: sdk.t("media.opening") }), sdk.t("media.reading", { percent: file.size ? Math.floor((read / file.size) * 100) : 0 })));
  };
}
