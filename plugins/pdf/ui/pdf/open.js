// Opens documents with the pdf.js release in ui/vendor. The file is read in parts as pdf.js asks
// for them, so a large one opens at once.

const VENDOR = new URL("../vendor/", import.meta.url).href;
const PART = 1024 * 1024;

let loaded;

/** A thread for pdf.js; null where the page may have none. */
async function thread() {
  try {
    // The page may not start a thread from another address, so its code is handed over.
    const code = await (await fetch(`${VENDOR}pdf.worker.min.mjs`)).blob();
    const url = URL.createObjectURL(new Blob([code], { type: "text/javascript" }));
    try {
      const worker = new Worker(url, { type: "module" });
      const ready = await new Promise((done) => {
        const wait = setTimeout(() => done(false), 5000);
        const end = (how) => {
          clearTimeout(wait);
          done(how);
        };
        worker.addEventListener("message", () => end(true), { once: true });
        worker.addEventListener("error", (event) => {
          event.preventDefault();
          end(false);
        }, { once: true });
      });
      if (ready) return worker;
      worker.terminate();
    } finally {
      URL.revokeObjectURL(url);
    }
  } catch {
    // Read in the page itself.
  }
  return null;
}

/** pdf.js and what does its work, once for all documents. */
function library() {
  loaded ??= (async () => {
    const pdfjs = await import(`${VENDOR}pdf.min.mjs`);
    const port = await thread();
    if (!port) globalThis.pdfjsWorker ??= await import(`${VENDOR}pdf.worker.min.mjs`);
    return { pdfjs, worker: port ? new pdfjs.PDFWorker({ port }) : new pdfjs.PDFWorker() };
  })();
  loaded.catch(() => (loaded = undefined));
  return loaded;
}

/**
 * Opens `file`. `password(wrong)` is asked for one when it needs one; its answer null, or no
 * `password`, gives up with an error named `PasswordException`. Resolves with pdf.js, the document
 * and what closes it.
 */
export async function openPdf(file, password) {
  const { pdfjs, worker } = await library();
  const source = new pdfjs.PDFDataRangeTransport(file.size, null);
  let failed;
  const broken = new Promise((_, reject) => (failed = reject));
  broken.catch(() => {});
  source.requestDataRange = (begin, end) => {
    void (async () => {
      const bytes = new Uint8Array(end - begin);
      for (let at = begin; at < end; ) {
        const part = await file.bytes(at, Math.min(PART, end - at));
        if (part.length === 0) throw new Error("the file became shorter");
        bytes.set(part, at - begin);
        at += part.length;
      }
      source.onDataRange(begin, bytes);
    })().catch(failed);
  };
  const task = pdfjs.getDocument({
    range: source,
    worker,
    rangeChunkSize: 256 * 1024,
    disableAutoFetch: true,
    disableStream: true,
    cMapUrl: `${VENDOR}cmaps/`,
    cMapPacked: true,
    standardFontDataUrl: `${VENDOR}standard_fonts/`,
    wasmUrl: `${VENDOR}decoders/`,
    useWasm: false,
    useWorkerFetch: false,
    verbosity: 0,
  });
  task.onPassword = (give, reason) => {
    void (async () => {
      const said = password ? await password(reason === pdfjs.PasswordResponses.INCORRECT_PASSWORD) : null;
      give(said === null ? new pdfjs.PasswordException("no password", reason) : said);
    })();
  };
  try {
    const doc = await Promise.race([task.promise, broken]);
    return { pdfjs, doc, broken, close: () => void task.destroy() };
  } catch (reason) {
    void task.destroy();
    throw reason;
  }
}

/** Why a document cannot be shown or read, in words. */
export function why(sdk, reason) {
  if (reason?.name === "PasswordException") return sdk.t("pdf.locked");
  if (reason?.name === "InvalidPDFException") return sdk.t("pdf.broken");
  return sdk.t("pdf.failed", { reason: reason?.message ?? String(reason) });
}
