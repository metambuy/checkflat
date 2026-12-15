import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { deleteMessage } from "./deleteMessage.ts";
import { interpolate } from "../interpolate.ts";

const table = (lang: "en" | "pt"): Record<string, string> =>
  JSON.parse(readFileSync(fileURLToPath(new URL(`../../../i18n/${lang}.json`, import.meta.url)), "utf8"));

const say = (lang: "en" | "pt", e: Parameters<typeof deleteMessage>[0]) => {
  const m = deleteMessage(e);
  return interpolate(table(lang)[m.key], m.params);
};

test("a frozen number: never reused, nothing else moves", () => {
  const e = { ref: "LAM-A-02", provisional: false, after: 3, nextRef: "LAM-A-03", nextNewRef: "LAM-A-03", reissuedSeq: null };
  assert.equal(deleteMessage(e).key, "pin.delete_confirm");
  assert.equal(say("pt", e), "Eliminar o marcador LAM-A-02? O número não será reutilizado.");
  assert.equal(say("en", e), "Delete pin LAM-A-02? Its number will not be reused.");
});

test("a provisional number with later ones: they move down, the first one is named", () => {
  const e = { ref: "LAM-A-02", provisional: true, after: 3, nextRef: "LAM-A-03", nextNewRef: "LAM-A-02", reissuedSeq: null };
  assert.equal(deleteMessage(e).key, "pin.delete_shift");
  assert.equal(say("pt", e), "Eliminar o marcador LAM-A-02? Os números ainda são provisórios: as 3 observações seguintes recuam um número (LAM-A-03 passa a LAM-A-02…).");
  assert.equal(say("en", e), "Delete pin LAM-A-02? Numbers are still provisional: the next 3 observations move down one number (LAM-A-03 becomes LAM-A-02…).");
  const one = { ...e, after: 1 };
  assert.equal(deleteMessage(one).key, "pin.delete_shift_one");
  assert.equal(say("pt", one), "Eliminar o marcador LAM-A-02? Os números ainda são provisórios: LAM-A-03 passa a LAM-A-02.");
  assert.equal(say("en", one), "Delete pin LAM-A-02? Numbers are still provisional: LAM-A-03 becomes LAM-A-02.");
});

// Review of PR 12, finding 1: per-project numbering mixes fractions in one sequence, so the next
// observation keeps its fraction and only takes the number.
test("per project with mixed fractions: the next observation's new ref, not the deleted one", () => {
  const one = { ref: "LAM-03", provisional: true, after: 1, nextRef: "LAM-A-04", nextNewRef: "LAM-A-03", reissuedSeq: null };
  assert.equal(say("pt", one), "Eliminar o marcador LAM-03? Os números ainda são provisórios: LAM-A-04 passa a LAM-A-03.");
  assert.equal(say("en", one), "Delete pin LAM-03? Numbers are still provisional: LAM-A-04 becomes LAM-A-03.");
  const many = { ref: "LAM-A-02", provisional: true, after: 2, nextRef: "LAM-B-03", nextNewRef: "LAM-B-02", reissuedSeq: null };
  assert.equal(say("pt", many), "Eliminar o marcador LAM-A-02? Os números ainda são provisórios: as 2 observações seguintes recuam um número (LAM-B-03 passa a LAM-B-02…).");
  assert.equal(say("en", many), "Delete pin LAM-A-02? Numbers are still provisional: the next 2 observations move down one number (LAM-B-03 becomes LAM-B-02…).");
});

// Review of PR 12, finding 2: only the number comes back, to the next new observation of the same
// sequence; its ref depends on that observation's fraction, so none is named.
test("the last provisional number: the number goes back to the sequence, no ref named", () => {
  const e = { ref: "LAM-A-04", provisional: true, after: 0, nextRef: null, nextNewRef: null, reissuedSeq: 4 };
  assert.equal(deleteMessage(e).key, "pin.delete_last");
  assert.equal(say("pt", e), "Eliminar o marcador LAM-A-04? Os números ainda são provisórios: o número 4 passa para a próxima observação nova da mesma sequência.");
  assert.equal(say("en", e), "Delete pin LAM-A-04? Numbers are still provisional: number 4 goes to the next new observation in the same sequence.");
  for (const lang of ["en", "pt"] as const) assert.ok(!table(lang)["pin.delete_last"].includes("{ref}", table(lang)["pin.delete_last"].indexOf("?")), `${lang}: no ref after the question`);
});

test("every new string exists in both languages; the scope lock explains itself without a count", () => {
  for (const lang of ["en", "pt"] as const) {
    const t = table(lang);
    for (const k of ["pin.delete_shift", "pin.delete_shift_one", "pin.delete_last", "ref.provisional", "ref.provisional_hint", "settings.scope_locked", "settings.scope_locked_provisional", "error.scope_locked"]) {
      assert.ok(t[k], `${lang}: ${k}`);
    }
    for (const k of ["settings.scope_locked", "settings.scope_locked_provisional"]) assert.ok(!t[k].includes("{count}"), `${lang}: a locked scope can have 0 observations`);
  }
});
