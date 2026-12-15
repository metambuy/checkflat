import { test } from "node:test";
import assert from "node:assert/strict";
import { keepTogether } from "./nobreak.ts";

// Review of PR 12, item 7: at 360 px "LAM-A-02" broke into "LAM-A-" / "02" in the pin bar and the
// delete question.
test("every ref in a delete question is its own unbreakable piece", () => {
  const text = "Delete pin LAM-03? Numbers are still provisional: LAM-A-04 becomes LAM-A-03.";
  assert.deepEqual(keepTogether(text, ["LAM-03", "LAM-A-04", "LAM-A-03"]), [
    { text: "Delete pin ", keep: false },
    { text: "LAM-03", keep: true },
    { text: "? Numbers are still provisional: ", keep: false },
    { text: "LAM-A-04", keep: true },
    { text: " becomes ", keep: false },
    { text: "LAM-A-03", keep: true },
    { text: ".", keep: false },
  ]);
});

test("the text is unchanged, a ref is kept whole when another is its prefix, and nothing to keep is one plain piece", () => {
  const text = "Pin LAM-A-02 and LAM-A-0";
  const pieces = keepTogether(text, ["LAM-A-0", "LAM-A-02", null]);
  assert.equal(pieces.map((p) => p.text).join(""), text);
  assert.deepEqual(pieces.filter((p) => p.keep).map((p) => p.text), ["LAM-A-02", "LAM-A-0"]);
  assert.deepEqual(keepTogether("Delete this report?", []), [{ text: "Delete this report?", keep: false }]);
  assert.deepEqual(keepTogether("", ["X-01"]), []);
});
