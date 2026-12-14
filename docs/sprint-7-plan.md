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
