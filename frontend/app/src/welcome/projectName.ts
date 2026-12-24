/** The name of the project at `address` (a URL, `host:path` or a folder): its last part. */
export function projectName(address: string): string {
  const last = address.trim().replace(/[?#].*$/, "").replace(/[\\/]+$/, "").split(/[\\/:]/).pop() ?? "";
  return last.replace(/\.git$/, "");
}
