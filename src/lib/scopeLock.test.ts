import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { scopeLockKey } from "./scopeLock.ts";

const table = (lang: "en" | "pt"): Record<string, string> =>
  JSON.parse(readFileSync(fileURLToPath(new URL(`../../i18n/${lang}.json`, import.meta.url)), "utf8"));

// Review of PR 12, finding 4: before any report, nothing has been sent and the lock can be released.
test("before any freeze the text says deleting all observations frees the scope, and no reports or new project", () => {
  const key = scopeLockKey({ numbersFrozen: false });
  assert.equal(key, "settings.scope_locked_provisional");
  assert.equal(table("en")[key], "This can't be changed while numbers are issued. No report includes them yet, so deleting all observations frees the scope again.");
  assert.equal(table("pt")[key], "Não pode ser alterado enquanto houver números atribuídos. Ainda nenhum relatório os inclui, por isso eliminar todas as observações volta a libertar o âmbito.");
  for (const lang of ["en", "pt"] as const) assert.ok(!/report.*sent|enviados|new project|projeto novo/i.test(table(lang)[key]), lang);
});

test("after a freeze the text keeps the sent reports and the new project", () => {
  const key = scopeLockKey({ numbersFrozen: true });
  assert.equal(key, "settings.scope_locked");
  assert.match(table("en")[key], /reports already sent.*create a new project/);
  assert.match(table("pt")[key], /relatórios já enviados.*crie um projeto novo/);
});
