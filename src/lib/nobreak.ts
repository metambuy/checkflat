// Refs such as "LAM-A-02" must never break at a hyphen ("LAM-A-" / "02"): a browser treats a hyphen
// as a place to wrap. keepTogether splits a text into pieces, marking the given strings (the refs it
// names) so the page can show them in a `white-space: nowrap` span (`.nb`, app.css). Review of
// PR 12, item 7. Pure, unit-tested.
export interface Piece {
  text: string;
  keep: boolean;
}

export function keepTogether(text: string, keep: readonly (string | null | undefined)[]): Piece[] {
  // Longest first, so a ref that contains another (LAM-A-02 / LAM-A-0) is kept whole.
  const words = [...new Set(keep.filter((k): k is string => !!k))].sort((a, b) => b.length - a.length);
  const pieces: Piece[] = [];
  let plain = "";
  let i = 0;
  while (i < text.length) {
    const hit = words.find((w) => text.startsWith(w, i));
    if (hit) {
      if (plain) pieces.push({ text: plain, keep: false });
      plain = "";
      pieces.push({ text: hit, keep: true });
      i += hit.length;
    } else {
      plain += text[i];
      i += 1;
    }
  }
  if (plain) pieces.push({ text: plain, keep: false });
  return pieces;
}
