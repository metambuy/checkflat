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

---

# Part 7c: visits and follow-ups (plan approved 2026-12-16)

## Context
M8 and the client's report rule of 2026-10-01 are the last open part of Sprint 7. Today every observation is open for ever: nothing writes `visit`, `created_visit_id`, `resolved_visit_id`, `resolved_at` or `photo.visit_id`. 7c adds visits, follow-up (resolve / reopen) and the closed part of the report.

Branch `sprint-7c` from `main` (`dec0a75`), one PR into `main`. **Migration 4** → super review before the merge (set up by Martín); stop with the PR open, CI green and E1–E8 recorded. Out of scope: archive import/export, the Sprint 8 must-fixes, the S2 summary table, the S3 report filter. Client answers come later; **question 1 (section 9) must be settled before the merge**.

**Martín's addition at approval (2026-12-16):** when the open visit's date is not today, "+" and Resolver ask "Continuar a Visita N (dd.mm) ou terminar e iniciar nova?" (EN/PT), with a test and an emulator check (**E8**). Reading used here: the question is asked on the first "+" or Resolver of that visit in this run of the app; after "Continuar" it is not asked again for that visit until the app restarts (otherwise 50 observations would mean 50 questions). "Terminar e iniciar nova" closes the old visit and opens the start dialog (date today); Cancelar does nothing.

## 1. What the schema has

| Need | v3 today | Verdict |
|---|---|---|
| Visit with date, attendees | `visit(id, project_id, date, attendees, notes, report_lang, created_at)` | enough |
| Visit an observation was created in | `observation.created_visit_id` | exists, always NULL |
| Resolved visit and date | `resolved_visit_id`, `resolved_at` | exist, always NULL |
| Visit a photo was taken in | `photo.visit_id` | exists, always NULL |
| Is a visit open or closed | nothing | **add `visit.closed_at`** |
| One open visit per project | nothing | **add a partial unique index** |
| A fixed "Visita 2" for printed reports | nothing | **add `visit.number`** |

`visit.notes` and `visit.report_lang` stay unused (the language is chosen at generation, D-028).

## 2. Migration 4 (`migrations.rs`, `SQL_V4`, `LATEST_VERSION = 4`)
Additive plain SQL; no `foreign_key_check()` (D-031: an old dangling row must not stop the app starting).
1. `ALTER TABLE visit ADD COLUMN number INTEGER NOT NULL DEFAULT 0`, `ADD COLUMN closed_at TEXT`.
2. **Visita 1:** for each project with observations that have no `created_visit_id`, one visit (a temp table holds project → new id): UUID from `randomblob`, date = `COALESCE(date(min(created_at)), date('now'))` of those observations (UTC day, editable), `created_at` = their first `created_at`.
3. Fill only the NULLs: `created_visit_id` of those observations and `visit_id` of their photos. `updated_at` untouched. Nothing is deleted and no non-NULL value is overwritten.
4. Number every visit per project by `(created_at, id)`; close every visit (`closed_at` = now), so the next "+" asks to start a visit instead of silently recording the next trip in Visita 1.
5. `UNIQUE INDEX (project_id, number)` and `UNIQUE INDEX (project_id) WHERE closed_at IS NULL`.

Why a real row and not "NULL means visit 1": every query, the report and the Sprint 8 archive would otherwise carry that special case for good. Limit: a project really visited several times becomes one Visita 1 (client question 1). Backup: D-008 writes `checkflat.db.bak-v3`, unchanged.

## 3. Core
- **`repo/visits.rs`** + `models::Visit { id, projectId, number, date, attendees, closedAt, createdAt }`: `start` (refuses with `visit_open`; number = max + 1; date `yyyy-mm-dd` validated; attendees trimmed, ≤ 500 characters), `update` (date, attendees; also after closing), `close`, `discard` (open visit nothing refers to, `visit_in_use` otherwise), `open_for`, `current` (the open one, else the latest), `list`, `status` (latest visit + counts: open from earlier visits, resolved here, new here).
- **`observations.rs`:** `create_observation` needs an open visit (`no_open_visit`) and records it on the observation and its photos; photos added in an edit get the open visit (NULL if none is open: an office edit stays possible); `resolve` (needs an open visit; stores visit and time; idempotent); `reopen` (only in the visit that resolved it: `reopen_other_visit`; `no_open_visit` when none is open); `list_for_project` (all), `list_closed_for_project`.
- **Carry-over is derived, not copied:** open and created in an earlier visit. "Leave it open" is no action.
- **`fractions::summary`** gains `closed`; "Sem fração" and unlisted codes also appear when they have only closed observations.
- **Numbering (7b) unchanged:** resolved observations keep their place in the sequence and renumber with it while it is provisional.

## 4. Report
- **Visit:** the open one, else the latest; a project with no visit gets no visit line.
- **Cover:** "Visita 2 · 16.12.2026"; attendees only if filled; the existing report date and fractions; "Fechadas nesta visita (n)" with ref, plan and the start of the description (left out when empty).
- **Open observations:** as today, ascending by reference.
- **"Observações fechadas":** all closed since the project started, same fraction selection and order; **text only** (ref, plan, description, opened in / closed in with visit and date), so memory stays flat.
- **Freeze:** `collect` freezes the sequences of open **and** closed observations, through `sequences::freeze`, in the same transaction (7b decision 1).
- **Metadata:** `ReportMeta` gains an optional `visit { id, number, date }` (`#[serde(default)]`); **`META_VERSION` stays 2** (a bump would hide every existing report). The history row shows the visit; file names do not change.

## 5. UI (EN/PT)
- **Visit card** on the project screen, above Frações: status, attendees, counts; Iniciar / Editar / Terminar (says how many open observations pass on) / Anular while empty.
- **Start dialog** (date today, attendees optional). "+" on a plan and Resolver open it when no visit is open, then continue. **Visit gate** (Martín's addition): open visit whose date is not today → "Continuar a Visita N (dd.mm) ou terminar e iniciar nova?" [Continuar] [Terminar e iniciar nova] [Cancelar].
- **Observation list:** chips Em aberto (default) / Resolvidas / Novas nesta visita, combined with the fraction chips, kept in the route; each row a 44 px Resolver / Reabrir button beside the tap area; thumbnails only for the rows shown.
- **Plan:** resolved pins green, under the open ones; Resolver / Reabrir takes the place of "+" while a pin is selected (360 px has no room for a sixth button). Resolved in an earlier visit: "resolvida", no button.
- **Report card:** counts read "5 em aberto · 3 fechadas"; history rows show the visit.

## 6. Tests
- **Migration v3 → v4** on a fixture written with migrations 1–3 and real-looking data (UUIDs, Portuguese texts, ISO times around midnight and the DST change, both numbering scopes with gaps, `report` and `migration` freeze rows, annotated photos, a project with no observations, a code missing from the fraction list, a visit row that already exists): every column of every table equal to the v3 file except the filled NULLs; Visita 1 exactly where expected, closed, right date; `.bak-v3` is the untouched v3 file and no `.bak-v4` on reopening; a failure at the first statement and one after the backfill leave v3 with every row; v1 → v4 and v2 → v4; a dangling row does not stop startup. Also run by hand on a copy of the emulator's 7b database (never committed).
- **Core:** one open visit (rule and index); visit on observations and photos; resolve, reopen in the same visit, refusal in a later one; carry-over across three visits; discard refused once used; a provisional sequence with a resolved row renumbers.
- **Report:** closed section, order, no closed photo in the PDF; cover list only this visit's; attendees absent when empty; subset by fraction; a sequence with only closed observations freezes; v2 metadata without `visit` still listed.
- **Frontend:** filters and route memory, which action a pin offers, the start-visit prompt, **the visit gate** (no visit → start; open today → ok; open earlier date → ask; after Continuar → ok), error texts.
- **Mutation checks:** closed left out of the freeze; the backfill overwriting non-NULLs; no open-visit check; reopen allowed in a later visit; the cover listing all closed; the gate asking for a visit of today.
- Gates: `pnpm check`, `pnpm test`, `cargo test --workspace --all-features`, clippy `-D warnings`; core and report tests on Windows CI. Test helpers and `dev_seed_observations` start a visit first.

## 7. Device checks
Emulator (7b data backed up first): **E1** 7b → 7c upgrade (v4, `.bak-v3`, Visita 1 closed, refs and old reports intact); **E2** start Visita 2, resolve two, reopen one, add one, report (cover, closed section, history row); **E3** Visita 3: the earlier closed one is in the section but not on the cover and has no Reabrir; **E4** report on a fraction with only closed observations; **E5** kill mid-visit and behind the camera; **E6** 360 px and large font, EN/PT, the date field; **E7** delete in a provisional sequence that has a resolved observation; **E8 (addition)** the visit gate: an open visit dated yesterday → "+" and Resolver ask; Continuar → no further question; Terminar e iniciar nova → new visit dated today; Cancelar → nothing changes; an open visit dated today → no question.
P30 (Martín, by touch, installed over build 100): E1–E3, E6, E8 and the full report's time (≈ 21 s expected). Windows: CI only; items added to D-029's checklist, pending the preview.

## 8. Commits, docs, super review
1. First commit: this plan. Then one commit each: migration → visits → resolve/reopen and summary → report data and freeze → template and metadata → commands → UI → frontend tests.
2. Docs: **D-032**, CHANGELOG, plan §0, §3 (data model v4), §4.
3. Draft PR after the first push; ready when CI is green and E1–E8 are recorded. Super review set up by Martín. Focus listed in the PR: the backfill and "only NULLs filled", failure leaves v3, the one-open-visit rule, closed observations in the freeze transaction, old report metadata still readable, the visit gate, EN/PT texts.

## 9. Questions for the client
Work starts on the defaults; **question 1 before the merge**.
1. Everything recorded so far becomes "Visita 1" in each project. Has he visited some building more than once with the app? *(Default: one Visita 1, date editable.)*
2. Closed observations in the report: is text enough (ref, plan, description, when opened and closed), or does he also want the plan crop? *(Default: text only.)*
3. A closed problem comes back at a later visit: reopen the same number, or a new observation? *(Default: a new one; a closed one can be reopened only in the visit that closed it.)*
4. At a follow-up, may an open observation get photos beyond the limit of 3? *(Default: no, 3 in total.)*
5. Closed observations on the plan: stay visible in green, or disappear? *(Default: visible.)*
6. Cover: both the visit date and the report date? *(Default: both.)*

## 10. Decisions accepted by approving
Visita 1 is created by the migration and starts closed; a new observation needs an open visit and the app offers to start one; an observation can be resolved in the visit it was created in; a terminated visit cannot be reopened and only an empty one can be discarded; Resolver replaces "+" in the selected pin's bar; the visit gate above.

---

# Part 7d: plan crop for closed observations, reopen in a later visit (plan approved 2026-12-17)

## Context
The client's answers of 2026-12-17 (plan §0, D-032) changed two things 7c built: the report's closed section gets the **plan crop** (still no photos), and a closed problem that comes back is **reopened with the same number, also in a later visit**. The full report's time has also not been measured on the P30 since 7c, and the closed section now gets images.

Branch `sprint-7d` from `main` (`ca15ea0`), one PR into `main`. Out of scope: Sprint 8, client question 5 (closed pins on the plan stay green), and D-032's backlog item (cancelling a visit during a report run).

**Martín's decisions at approval (2026-12-17):**
- Keep only the last closure, so **no migration**.
- Keep the "Reaberta · fechada na Visita N" line.
- **Addition:** audit every query and UI check that reads `resolved_visit_id` (cover, closed section, Resolvidas filter, pin colour, counts, discard/empty checks, the report's collect and freeze), so that a reopened observation (`resolved_at` NULL, `resolved_visit_id` kept) is open everywhere; a test reopens in a later visit and checks each of them.
- **Addition:** D-033 notes that Sprint 8's archive must carry this rule.
- Build, run the emulator checks, then **stop before the P30 re-measure** and show the E5 PDF.

## 1. The earlier resolution: kept without a migration
The schema stays at v4. "Open" already means `resolved_at IS NULL`. Reopening in a later visit clears `resolved_at` and keeps `resolved_visit_id`:

| State | `resolved_at` | `resolved_visit_id` |
|---|---|---|
| Open, never closed | NULL | NULL |
| Closed | time | the visit that closed it |
| Reopened in a later visit (new) | NULL | the visit that had closed it |

Not kept, accepted:
- Closed again: the new closure replaces the old one, which is then only in the PDF made at the time.
- The visit that reopened it is not recorded, so a visit whose only action was a reopening still counts as empty and can be cancelled. The observation stays open.
- Reopened in Visita 3, resolved there by mistake, then Reabrir: the note about Visita 2 is lost.

## 2. Core
- `observations::reopen` still needs an open visit. In the visit that resolved the observation it clears both columns (an undo, as in 7c); in a later one only `resolved_at`. Numbers, counters and `sequence_freeze` are not touched (7b).
- `visits::status`: `resolved_here` also requires `resolved_at`. Otherwise: closed in Visita 2, reopened in Visita 3, Visita 3 cancelled, and Visita 2 counts it as resolved.
- `Observation` gains `resolvedVisitNumber` and `resolvedVisitDate` (a join in the shared SELECT), which the plan screen's question needs; they replace the row's own number.
- `reopen_other_visit` goes, with its texts.

## 3. Report
- One crop function for the open and the closed observations: same image, same blue labelled pin. No photos and no overview for a closed one. A plan not prepared on the device shows the placeholder.
- A closed entry: ID and plan title, the 80 mm crop with the description and the opened/closed line beside it; text taller than the crop goes below it.
- A closed entry stays whole up to 240 mm (the body is 261 mm). Only a taller one may break, its header and crop kept together.
- Cover and closed section, for an observation closed in V2, reopened in V3 and closed in V4:

| Report made in | Cover "Fechadas nesta visita" | Where it appears |
|---|---|---|
| V2 | listed | closed, "Fechada na Visita 2" |
| V3 | not listed | open |
| V4 | listed | closed, "Fechada na Visita 4" |
| V5 | not listed | closed, "Fechada na Visita 4" |

- A reopened entry in the open list says "Reaberta · fechada na Visita 2 · 10.12.2026" on its ID line.

## 4. App (EN/PT)
- Reabrir on every resolved row and pin. In the visit that resolved it, at once, as in 7c. Otherwise a question ("Reabrir LAM-A-01? Foi resolvida na Visita 2 (10.12.2026). Volta a ficar em aberto, com o mesmo número."), then the visit gate, then the reopening.
- List: a reopened row says "reaberta · resolvida na Visita 2". Plan: the pin returns to the open colour.

## 5. Tests
- Core: close, reopen, close and reopen across four visits; same-visit undo and no open visit; reopen then cancel the visit; frozen and provisional sequences; the audit test.
- Report: the V2–V5 table on the data and the PDF's text; one labelled crop per closed entry and no photo or overview; the same crop bytes open and closed; no entry split between pages; the 150-line description still flows; the placeholder without tiles.
- Frontend: the action each row offers; cancelling the question or the gate changes nothing.
- Mutation checks, one for each new rule. Gates: `pnpm check`, `pnpm test`, `cargo test --workspace --all-features`, clippy `-D warnings`; Windows through CI.

## 6. Emulator checks (data backed up first)
- **E1** Install over 7c: still v4, data and old reports intact.
- **E2** Close two in Visita 2; in Visita 3 reopen one from the list and one from the plan.
- **E3** Reports in V2 to V5 match the table.
- **E4** Reabrir with no visit open, and with a visit from another day; cancel at each step.
- **E5** A report with about 10 closed entries; Martín sees this PDF before the P30 run.
- **E6** Reopen, cancel the visit, force-stop, relaunch.
- **E7** 360 px and large font, EN and PT.

## 7. P30 re-measure (after Martín's go)
Closing some of the 56 observations would make the report lighter (each loses its photos and keeps one crop), so all 56 stay open and **40 closed ones are added** to "Perf A1 4a", in their own fraction, through a dev-only seed option. Leaving that fraction out gives the D-029 set again.

| Run | Content | Expected |
|---|---|---|
| A | 56 open | D-029: ≈ 21 s, ≈ 534 MB |
| B | 56 open + 40 closed | ≈ 28 s, ≈ 560–570 MB (an estimate) |

Method as in D-029 with the fast sampler, order A, B, A, B, driven by adb; a local `dev-seed` build over the CI one with data kept, the CI build back on afterwards. Pass: B ≤ 650 MB and ≤ 60 s; the cost per closed crop is recorded, because this section grows for the project's whole life. If it fails: stop and show the numbers (first option: a smaller crop image for closed entries).

## 8. P30 checklist (by touch, final CI build)
1. Install over the current build: projects, visits and reports are still there.
2. In a test project, start a visit, resolve two observations, end the visit.
3. Start the next visit. In Resolvidas, tap Reabrir on one: the question names the earlier visit. Confirm: it is in Em aberto with the same number.
4. On the plan, select the other one (green) and tap Reabrir, then Cancelar: still green. Repeat and confirm: no longer green.
5. Generate a report: both are among the open ones with the "Reaberta" line, and not on the cover's closed list.
6. Resolve one again and generate: it is on the cover and in "Observações fechadas" with this visit's number.
7. In that PDF, each closed entry has its crop and numbered pin, no photos, and is not split between pages.
8. End the visit and tap Reabrir on a resolved one: after you confirm, the app asks to start a visit.

## 9. Commits and docs
Plan, core, report, app, dev seed option, docs: **D-033** (replaces D-032's reopen rule and text-only section), CHANGELOG, plan §3 and §4. End: PR into `main` open, CI green, emulator and P30 results recorded. Windows pending the preview.
