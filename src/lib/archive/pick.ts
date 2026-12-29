// Picking the archive to import (Sprint 8b, D-035). The backend copies the file (up to 2 GB) and checks
// it, which can take a while; if the dialog is closed meanwhile, nobody holds the copy's token any
// more, so it is discarded here. Pure, so it is unit-tested.
export interface PickDeps<P> {
  /** Null when the picker was cancelled. */
  pick: () => Promise<P | null>;
  /** The dialog is gone. */
  closed: () => boolean;
  discard: (token: string) => Promise<unknown>;
}

/** The picked file, null when cancelled, or "closed" when the dialog closed first: nothing left to do. */
export async function pickArchive<P extends { token: string }>(deps: PickDeps<P>): Promise<P | null | "closed"> {
  const picked = await deps.pick();
  if (!deps.closed()) return picked;
  if (picked) await deps.discard(picked.token).catch(() => {}); // the sweep takes it otherwise
  return "closed";
}
