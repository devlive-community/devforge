// How the indexing of a window's project stands, as the core tells it (`index/status`,
// `index/changed`).

export interface IndexStatusParams {
  root: string;
  state: "indexing" | "ready" | "paused";
  done: number;
  total: number;
}

/** The percentage done, whole. */
export function percent(status: IndexStatusParams): number {
  return status.total === 0 ? 0 : Math.floor((status.done * 100) / status.total);
}
