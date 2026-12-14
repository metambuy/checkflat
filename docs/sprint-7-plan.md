# Sprint 7a — client feedback from the v0.1 preview (plan approved 2026-12-02)

Branch `sprint-7a` from `main` (19bbf8c). Stop when the PR is open and CI is green. Visits move to 7b.

Martín's answers: "Sem fração" sorts **first** (PDF and Fractions section); the in-app observation list stays **newest first**. Addition approved with the plan: fix the project screen's overlapping layout seen on the client's Xiaomi (see 8).

**No SQLite migration**: fraction selection and report history live in per-report metadata files; the blank-fraction sequence reuses `project.next_seq`; counts are queries. If a migration turns out to be needed: stop and tell Martín first.

## 1. Fractions on the project screen
- Core: open observations per fraction; every listed fraction (also 0), "Sem fração" (`""`) only when present, first. Command `fraction_summary`.
- Natural order of codes (`2E` before `10A`, case-insensitive): `refs::fraction_cmp`, used by `fractions::list`, chips, report.
- UI: "Frações" card under the report card; a row = code + "n observações"; tap → observation list filtered (`""` = "Sem fração" chip). Hidden when no fractions and no observations.

## 2. Report history (replaces D-028's one latest report and its prune)
- `reports/<project>-<stamp>.pdf` + `reports/<project>-<stamp>.json` (metadata v2: `id`, `fractions` null = all or list with `""`). The v1 `reports/<project>.json` is converted by the startup sweep (`fractions: null`), new file written before the old is removed.
- One writer `write_via_part(dest, part, fill)`: part → fsync → rename, part removed on failure; used by `write_report`, `share_copy`, `save_copy`.
- `write_report` prunes nothing. `list` (newest first, same checks as `latest` had), `get`, `delete` (metadata, PDF, share folder; held file on Windows logged). `latest()` goes. Share/save take a report id. Project delete removes all.
- Sweep (live projects): convert v1, remove part files, PDFs without own metadata, metadata without its PDF/with wrong size.
- Commands: `list_reports`, `delete_report`; open/share/save take the report id; `generate_report` takes `fractions`. The WebView never passes a path.

## 3. Selection and PDF order
- Selection null = all, else codes (`""` = none); empty/unknown refused. PDF order by (fraction, seq), `""` first (replaces "newest first", §0 2026-10-01). Cover line "Frações: …"/"Todas". File name `<project> - <fractions> - <date> - <LANG>.pdf` (cleaned; cut at 60 bytes to whole codes + ` +N`).

## 4. Blank fraction with numbers per fraction
- Own sequence (`seq_key = ''`, counter `project.next_seq`), `LAM-01`; pin label `01`; scope lock still holds. `fraction_required` removed (core, strings, `errors.ts`).

## 5. `reportRunning` from the backend after a reload
- `jobs.adoptBackendRun` registers the backend's run as a job (polls to its end), called by `App.svelte` and the card; `followReloaded` goes.

## 6. Report card
- Fraction chips (all on by default; none selected disables Generate; "n observações"), language as before; history list (date · fractions · language · pages · size) with Open + Share (Android) / Open + Save a copy (desktop) + Delete with confirmation. Wraps at 360 CSS px.

## 7. Docs
D-030 (incl. options only, no code, for renumbering after delete and changing the scope after the first number), CHANGELOG, plan §0 and §4.

## 8. Layout fix (Martín's addition, from the client's Xiaomi)
"Nuance Alvalade" wraps under the Renomear button; "Importar planta" overlaps the Observações card instead of sitting in the Plantas header. Long names wrap; header buttons go below or beside without overlapping; each section's buttons stay inside their own card.

## Tests
Per area as listed in the approved plan (reports files and sweep, blank sequence, natural order, counts, report selection/order/cover, adoptBackendRun, selection helpers, chips, error table) with mutation checks on: nothing removed on generate, the order, the blank sequence, adoptBackendRun. Gates: `pnpm check`, `pnpm test`, `cargo test --workspace --all-features`, clippy `-D warnings`.

## Device checks
Emulator E1–E10 as approved (upgrade, blank fraction, fractions section, subset report, full report, delete, kill, density reload with `main` first, project delete, 360 px). **E11 (addition):** every screen — projects, project, plan, observation sheet, list, settings, report card and history — at 360 CSS px (`wm density 480`) with `settings put system font_scale 1.3` and a larger `wm density`, in EN and PT, nothing overlapping, buttons inside their cards; then reset both (`font_scale 1.0`, `wm density reset`). The same on the P30 checklist.
P30 (Martín, by touch): the approved list plus the E11 pass. Windows: CI only; D-029's checklist gets the history items (pending preview).

---

# Part 7b: numbering rule B (plan approved 2026-12-14)

## Context
Client answers 2026-12-13 (plan §0, D-030): **gapless renumbering after a delete until the first report that includes the sequence, fixed afterwards**; **the scope lock stays**, with a clearer Definições message. Today (D-017/D-020) a deleted number is never reused (`LAM-A-01, 03`). 7b = numbering only; visits and follow-ups → **7c**; archive → **Sprint 8**.

Branch `sprint-7b` from `main` (`3d24d8c`), one PR into `main`. Migration 3 → **super review before the merge**; stop with the PR open and CI green.

**Martín's decisions (plan review, 2026-12-14):**
1. **Freeze when the refs are read**, in the same DB lock and transaction as `collect`. No printed ref can change during the ≈ 20 s render; a run that fails or is killed after that point still freezes (safe side: gaps stay).
2. **Migration 3 freezes every sequence that has issued a number** (has an observation, or its counter > 1): v0.1/7a reports may have been sent and the database cannot know which.
3. **Scope lock stays "any counter > 1"**: a project whose every observation is deleted before any report gets its counters back to 1, and its scope can change again. No extra column.

**Facts from the code:**
- `assign_ref` (`crates/checkflat-core/src/repo/observations.rs:120`) is the only writer of `seq`/`seq_key`/counters; `peek_seq` = `max(counter, max(seq)+1)`.
- `delete_pin` (`:244`) has no transaction and no renumbering.
- `UNIQUE(project_id, seq_key, seq)` and `CHECK (seq >= 1)` are checked row by row during an `UPDATE` (no deferred UNIQUE in SQLite) → shift one row at a time, ascending.
- Scope lock computed in `repo/projects.rs:21`.
- `checkflat_report::collect` (`crates/checkflat-report/src/data.rs:79`) is the only report read of observations; runs under the DB lock in `generate_report` (`src-tauri/src/commands/report.rs`), no explicit transaction; callers: the command and the report tests.
- `PlanScreen.deletePin` (`src/lib/screens/PlanScreen.svelte:258`) filters `pins` locally → must re-read (`api.listPins`). The observation list reloads on mount.
- D-008 backup (`apply_with`, `migrations.rs:176`) gives `checkflat.db.bak-v2` unchanged.

## 1. Migration 3 (`crates/checkflat-core/src/migrations.rs`), additive
```sql
CREATE TABLE sequence_freeze (
  project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
  seq_key    TEXT NOT NULL COLLATE NOCASE,  -- '' = project / blank-fraction sequence, else the fraction code
  frozen_at  TEXT NOT NULL,                 -- RFC 3339 UTC ms (D-009)
  source     TEXT NOT NULL CHECK (source IN ('report','migration')),
  PRIMARY KEY (project_id, seq_key)
);
-- decision 2
INSERT OR IGNORE INTO sequence_freeze SELECT DISTINCT project_id, seq_key, <now>, 'migration' FROM observation;
INSERT OR IGNORE INTO sequence_freeze SELECT id, '', <now>, 'migration' FROM project WHERE next_seq > 1;
INSERT OR IGNORE INTO sequence_freeze SELECT f.project_id, f.code, <now>, 'migration'
  FROM fraction f JOIN project p ON p.id = f.project_id WHERE p.seq_scope = 'fraction' AND f.next_seq > 1;
```
- `<now>` = `strftime('%Y-%m-%dT%H:%M:%fZ','now')`. `LATEST_VERSION = 3`.
- No `foreign_key_check()` (nothing rebuilt; an old dangling row must not stop the app starting).
- A table keyed by `seq_key` (mirrors the UNIQUE), not columns on `project`/`fraction`: the blank sequence and imported codes missing from the list have no row of their own. `seq_key` is never rewritten while a number exists (scope lock).

## 2. Core
New `crates/checkflat-core/src/repo/sequences.rs`: `is_frozen`, `freeze(tx, project_id, keys, source)` (`INSERT OR IGNORE`, first time kept), and the shared counter lookup (`project.next_seq` for `''`, else the fraction row) reused by `peek_seq` / `assign_ref`.

`observations.rs`:
- **`delete_pin`** in one transaction: read row + photo files → `DELETE` → if not frozen, `renumber`: rows of the sequence `ORDER BY seq`, `UPDATE … SET seq = i, updated_at = now WHERE id = ?` for rank `i` when it differs (ascending, so each slot is free; ranking also closes older gaps); counter = `n + 1`; `project.updated_at` touched → commit → remove files (D-010). Frozen: D-017 unchanged.
- **`delete_effect(id) -> { provisional, shifts, ref, next_ref }`**: later observations in the sequence across every plan.
- **`Observation.provisional`**: `NOT EXISTS` a freeze row for `(o.project_id, o.seq_key)`, in `SELECT`; `models.rs`, `api.ts`.
- Doc comments: "never reused **once frozen**"; why the lock can be released (decision 3).

**Report freeze** in `checkflat_report::collect`: `unchecked_transaction()` → read as now → `freeze` the distinct `project.seq_scope.seq_key(o.fraction)` of the returned observations (`source 'report'`) → commit. Per project: any subset freezes `''` (whole project); per fraction: only the included keys (`''` when blank ones are in). No observations → nothing frozen; refused selection → rolled back. `reports::delete` never touches the table. **7c:** the closed section goes through `collect`, so closed observations freeze too.

## 3. Commands
New `pin_delete_effect(id)` (`src-tauri/src/commands/observations.rs`, `lib.rs`), `api.pinDeleteEffect`. `generate_report` unchanged.

## 4. UI (EN/PT, `i18n/{en,pt}.json`)
- **Marker** "provisório"/"provisional", small and muted, with a title ("changes if an earlier observation in this sequence is deleted, until the first report that includes it"): observation list rows (`list/rows.ts` carries `provisional`), edit sheet "Ref.: … · provisório", the plan's selected-pin bar and pin list. Not on plan markers, not on the **new** sheet's preview (no number exists yet), not in the report (every printed ref is frozen).
- **Delete confirmation** via `pinDeleteEffect` + pure `deleteMessage(effect)`: frozen → unchanged "O número não será reutilizado."; provisional with later ones → "Os números ainda são provisórios: as {count} observações seguintes passam um número para trás ({next} passa a {ref})."; provisional and last → "O próximo número volta a ser {ref}." (final wording in review).
- **After a delete** the plan screen re-reads `pins`.
- **Definições**: lock unchanged; `settings.scope_locked` / `error.scope_locked` explain why: "…Mudar o âmbito obrigaria a renumerar todas as observações, e as referências deixariam de coincidir com as de relatórios já enviados. Para numerar de outra forma, crie um projeto novo." No `{count}` (can be 0 while locked). Wraps at 360 CSS px.

## 5. Tests
Core: (1) renumber per project across two plans, creation order, counter, `updated_at` only on shifted rows; (2) per fraction + blank, only that sequence, last deleted is issued again; (3) no renumber after freeze; (4) partial freeze (`[A]`, `[""]`, per-project `[A]` freezes all, empty/refused freezes nothing); (5) report delete and DB reopen don't unfreeze, project delete cascades; (6) `provisional`, `delete_effect`; (7) lock released only before any freeze; (8) 30 observations, delete `01` (descending order would hit UNIQUE).
Migrations: (9) v2 DB with data (per-project with a gap; per-fraction A, B, blank; fraction counter > 1 with no observations; project with no numbers) → v3: integrity/FK checks, freeze rows exactly per decision 2, rows and refs unchanged, delete in a migrated sequence keeps the gap; (10) `.bak-v2` = `user_version 2` with the rows, no `.bak-v3` on reopen; (11) v1 → v3; (12) table list / validate updated.
Report: (13) `collect` freezes exactly the included sequences; PDF refs still match after a later delete.
Frontend: `deleteMessage` (3 cases), `rows.ts`, settings string.
Mutation checks: no renumber; no freeze in `collect`; frozen check skipped; no backfill; descending order; report delete clearing freezes.
Gates: `pnpm check`, `pnpm test`, `cargo test --workspace --all-features`, clippy `-D warnings`; core tests also on Windows CI.

## 6. Device checks
Emulator (7a data backed up first): **E1** 7a → 7b upgrade (v3, `.bak-v2`, no marker on old numbers, gap kept); **E2** new per-fraction project, marker shown, delete A-02 shifts everywhere; **E3** report on A → A fixed, blank still renumbers; **E4** delete that report → A still frozen after restart; **E5** kill mid-run → frozen (decision 1); **E6** empty project before any report → scope can change; **E7** Definições at 360 CSS px, large fonts, EN/PT.
P30 (Martín, by touch, install over build 91 with `adb install -r`): E1–E4, E7. Windows: CI only; D-029 checklist gets "upgrade keeps data, `.bak-v2` written".

## 7. Commits and docs
1. First commit: this plan as "Part 7b" in `docs/sprint-7-plan.md`.
2. One commit each: migration → sequences/renumber/`provisional` → freeze in `collect` → command → UI and strings → frontend tests.
3. Docs: **D-031** "Migration 3: sequence freeze and renumbering until the first report" (D-030 points to it); CHANGELOG; plan §0, §3 (data model v3), §4 (7b = numbering, 7c = visits/follow-ups/resolved/closed section).
4. Draft PR after the first push; ready when CI is green and E1–E7 are recorded.

## 8. Super review
Stop with the PR open and CI green; Martín sets up the review (`/code-review ultra` is his). PR description lists the focus: migration (backfill, backup, v1→v3, failure leaves v2), renumber atomicity, freeze in `collect`'s transaction, lock-release rule, stale labels after a delete, EN/PT texts. Findings in D-031, one fix per commit with a test, CI again; deferred items to plan §4.

## Files
Core `migrations.rs`, `models.rs`, `repo/{sequences.rs (new), observations.rs, projects.rs, mod.rs}`, tests; report `data.rs`, `tests/report.rs`; Tauri `commands/observations.rs`, `lib.rs`; frontend `api.ts`, `PlanScreen`, `ObservationListScreen`, `ObservationSheet`, `ProjectSettingsScreen`, `list/rows.ts`, `deleteMessage` + test, i18n; docs `sprint-7-plan.md`, `decisions.md`, `checkflatPLAN.md`, `CHANGELOG.md`.

## Verification
All gates green locally and in CI (checks, signed APK with its size delta, Windows installer). Upgrade path on the emulator and the P30: `user_version 3`, `sequence_freeze` rows, `.bak-v2` via `run-as` + `sqlite3`. Behaviour E2–E7, with numbers read in the list and the database before and after each delete.

## Martín's additions at approval (2026-12-14)
1. `sequence_freeze.seq_key` must use the same collation (NOCASE) as `observation.seq_key` in `UNIQUE(project_id, seq_key, seq)`; a test with mixed-case fraction codes.
2. `collect` freezes only through `checkflat_core::repo::sequences::freeze` (no freeze SQL in the report crate).
3. D-031 and the PR description say plainly: **existing sequences are frozen by migration 3, so renumbering applies only to sequences with no numbers yet** (to tell the client).
4. Stop with the PR open and CI green; the super review is not run here.
