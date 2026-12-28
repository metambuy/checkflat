# Sprint 8: memory warning, project archive phone → laptop, must-fixes, Windows guard (plan approved 2026-12-23)

## Context
Sprint 8 closes the MVP (M10). The friend visits with the phone and makes the report on the laptop, so a project must move there whole, with its visits, numbers and reopened observations. The sprint also takes the memory warning proposed in D-033 (report memory grows with every closed entry), two must-fixes on imported fraction codes, and the missing check of the Windows installer. It ends with the v0.2 super review.

**Martín's decisions (2026-12-23):**
1. PR #15 (Sprint 7d) is merged first; `sprint-8a` branches from the updated `main`.
2. **Exporting freezes the project's numbers on the phone.** Otherwise the laptop's report would freeze them only on the laptop, and the phone could still renumber what the sent PDF names.
3. **The export confirmation says so** (8b): "Ao exportar, os números deste projeto ficam fixos (podem constar de relatórios feitos no computador)." EN: "Exporting fixes this project's numbers (they may appear in reports made on the computer)."
4. **Substituir's confirmation says plainly** (8b) that changes made on this computer to that project are replaced, and that reports made here stay.
5. **The S2 summary table moves to the backlog** as a client question (plan §4).

**Two PRs.** Stop after each PR is open with CI green; 8b starts only when asked.

| Part | Content | Review |
|---|---|---|
| **8a** | memory warning, must-fixes in the core, Windows dev-seed guard | normal code review |
| **8b** | archive export and import, "prepare plans" after import, version 0.2.0 | **v0.2 super review before the merge** |

**Migration: none, the schema stays v4.** The freeze on export reuses `source = 'report'`; archive data about reports lives in the metadata files. If one turns out to be needed: stop and tell Martín.

**Not in scope:** the S2 summary table, import on Android, export on Windows, sync or merging.

---

# Part 8a

## 1. Memory warning before generating
- **New `crates/checkflat-report/src/estimate.rs`**: a pure estimate from counts, and a reader of the counts of a selection that uses the same `resolve_selection` as `collect` (`data.rs`). It must not call `collect`, which freezes numbers.
- **Model**, fitted to D-033 (P30, app + WebView, D-029 rule): `317 + 1.1 × open + 0.9 × photos + 1.37 × closed + 2.2 × (plans − 1)` MB, limit **650**.

  | Case (1 plan) | Estimate | Measured |
  |---|---|---|
  | 56 open, 168 photos | 530 | 527 to 528 |
  | the same + 40 closed | 585 | 583 |
  | 40 closed alone | 372 | 371 |

  With 56 open it warns from about 88 closed entries. The open/photo split and the per-plan term are **inferred, not measured**; the P30 run in section 5 checks the slope for open entries. D-033's worst-case rule is about 28 MB higher, so this is a warning, not a guarantee.
- **UI** (`ReportCard.svelte`): on Generate, over the limit, a `ConfirmDialog` with [Gerar mesmo assim] [Cancelar]. It never blocks; if the estimate fails, it is logged and generation goes on.
  - PT: "Relatório grande: {open} em aberto com {photos} fotografias e {closed} fechadas. Pode faltar memória neste telemóvel. Para o reduzir, deixe frações de fora e faça mais do que um relatório."
  - EN: "Large report: {open} open with {photos} photos and {closed} closed. This phone may run out of memory. To make it smaller, leave fractions out and make more than one report."
  - With no fractions to choose, the last sentence is left out.
- **Android only.** The limit is a phone's; nothing has been measured on a laptop.

## 2. Must-fixes: codes with no fraction row (D-030 finding 4; D-031 finding 8)
Fixed twice: 8b's import always creates the rows, and the core stops depending on them.

| Problem | Fix in the core |
|---|---|
| Generate refuses a chip the card offers | `resolve_selection` accepts a listed code **or** one the project's observations carry (`fractions::known`) |
| A frozen sequence gives out a deleted number again | `delete_pin`, frozen branch: before deleting, create the missing row with its counter at max(seq) + 1, in the same transaction |
| A new row for such a code starts at 1 | `fractions::ensure` starts it at max(seq) + 1 of that sequence |
| The scope is not locked | `scope_locked` = a counter > 1 **or** the project has an observation **or** a freeze row (`repo/projects.rs`) |

The 7b rule stays: a project whose numbers were all deleted before any report can still change its scope.

## 3. Windows release guard for the seed command
The installer is compressed, so a search in it finds nothing. New CI step after the NSIS build, script `scripts/check-windows-release.sh`:
- unpack the installer with 7-Zip (on the runner) and take `checkflat.exe` from **inside it**;
- fail closed, as on Android: the exe must exist, `update_observation` must be found, `dev_seed_observations` must not.
- **Prove it once:** a throwaway branch with `--features dev-seed` must fail this step. Record the run in D-034, then delete the branch.

## 4. Tests
- Estimate: the three D-033 rows within 1%; it freezes nothing; a selection counts only its fractions.
- Must-fixes, on rows inserted without a fraction row: report on that code; delete the last number, then create, and the number is not reused; the lock holds; normal data behaves as before.
- Frontend: over/under the limit, no fractions, desktop, estimate failing.
- Mutation checks: one per row of the table in section 2, and the limit comparison.

## 5. Device checks
**Emulator:** A1 under the limit, no question. A2 over it (seed closed entries): text in EN/PT, Cancelar generates and freezes nothing, "Gerar mesmo assim" generates. A3 leaving `ZC` out removes the question. A4 360 px and large font.

**P30, on Martín's go** (project "Perf A1 4a" as in D-033, rebuilt if deleted; local `dev-seed` build with the CI key and the installed versionCode, then the CI APK back):
- one fraction only (about 19 open, 57 photos): checks the slope for open entries;
- 56 open + 95 closed (estimate ≈ 660): the question appears; generate anyway and measure with `pss-app-fast.sh`. **Pass:** the estimate is never below the measured peak (Martín, 2026-12-28, D-034; it replaces "within ±30 MB, else refit").
- First fix that script so its on-device loop ends with it (known flaw, D-033).
- Martín, by touch: the question, Cancelar, leaving a fraction out.

---

# Part 8b

## 1. Archive format (v1)
```
manifest.json          format 1, schema 4, app version, exportedAt, counts, missing photos
project.json           rows of project, fraction, plan, visit, observation, photo, sequence_freeze + report metadata
plans/<plan_id>.pdf
photos/<photo_id>.jpg
```
- **Rows as JSON, not a SQLite file.** The archive is untrusted, and opening a foreign database runs its schema and triggers. JSON goes through typed structs and our own validators.
- **Stored, not compressed.** PDFs and JPEGs hardly shrink, and refusing compressed entries rules out decompression bombs. Dependency: `zip` with no default features (choose a version that fits our `rust-version`, or raise it; record the APK size).
- **Left out:** tiles, thumbnails, `setting`, report PDFs, `file_path` (rebuilt from the ids).
- `resolved_at` and `resolved_visit_id` are written exactly as they are (D-033).

## 2. Export (new `crates/checkflat-core/src/archive/`: `format`, `export`, `import`)
1. `PRAGMA wal_checkpoint(TRUNCATE)` first, as D-010 asks. The rows come through the live connection, which already sees the WAL, so a busy checkpoint is logged and not an error.
2. In one transaction under the database lock: **freeze every sequence that has numbers** (`sequences::freeze`), then read the rows.
3. Keep the lock while copying the files, so no delete can slip in. Time this on the P30; if it takes more than about 5 s, stop and discuss.
4. Write through a part file, then rename. A missing photo is listed in the manifest and shown as a count; a missing plan PDF stops the export.

**Android UI:** an "Exportar" card on the project screen. The confirmation has decision 3's sentence. When ready: name, size, **Guardar** and **Partilhar**.
- **Guardar:** the dialog plugin's save dialog opened from Rust, then writing to the returned `content://` through `tauri-plugin-fs`, as plan import reads one. Check early that it truncates an existing file.
- **Partilhar:** the plugin's `sharePdf` also accepts `.zip`. The copy sits in the cache under `reports/<project>/`, so the FileProvider, its CI check and the 24 h purge do not change.
- Guardar comes first: a real project will often be over e-mail limits (20 to 25 MB).

## 3. Import (desktop)
"Importar projeto" on the Projects screen → file dialog opened from Rust → copy to `tmp/<token>.zip` (the sweep already removes old ones) → validate everything → preview (name, export date, counts) → choice → import.

| On this device | Choice |
|---|---|
| Project not here | Importar, same ids, so a later archive can replace it |
| Project already here | **Substituir** (asks again), **Criar cópia**, Cancelar |

- **Substituir** asks with decision 4's text, more strongly when local rows are newer than the archive. PT: "As alterações feitas neste computador a este projeto são substituídas pelas do ficheiro. Os relatórios feitos aqui mantêm-se." EN: "Changes made on this computer to this project are replaced by the file's. Reports made here stay." Refused while that project's report is running.
- **Criar cópia:** new ids everywhere, including the visits named in report metadata; name + " (cópia)". Later archives match the original, not the copy.

**Order that survives a kill at any point:**
1. Put the new files in place under names built from validated ids. An existing identical file is kept, so **its plan's tiles stay valid**; the same id with different content is refused (`archive_conflict`).
2. Substituir: save the old rows as JSON in `projects/.trash/<id>-<stamp>/`, kept 7 days.
3. One transaction: delete the old project, insert all rows, commit.
4. Then move files no longer referenced to that trash entry and write the report metadata.

A kill before the commit leaves the old project whole, and the startup sweep collects the extra files.

**Numbers on import:**
- Every code used by an observation or a freeze gets a fraction row in its canonical spelling, with its counter at least max(seq) + 1. The project counter follows the same rule.
- Substituir also keeps the laptop's own freezes and higher counters when the scope is the same, so a number printed there is not reused.

**Codes on import** (review of 8a, D-034; the core relies on both rules):
- **Refuse** the archive when any fraction code (in a fraction row, an observation's `fraction` or `seq_key`, or a freeze) differs from its validated form: `refs::validate_code(code)` fails or returns another text. This covers a space at either end; it is not trimmed silently.
- **Rewrite** observations (`fraction` and `seq_key`) and freezes to the canonical spelling: the listed code's, compared as `fractions::find` does (Unicode case, not SQLite's `NOCASE`). With no listed code, one spelling is chosen for all.
- If two spellings hold the same number, the rewrite would break the unique numbers: the archive is refused, never renumbered.

**Report history:** entries arrive without a PDF. `ReportMeta` gains an optional `pdfElsewhere` (`#[serde(default)]`, version stays 2); `list` and the sweep accept such an entry without its file, and the row says "PDF no outro dispositivo" with Delete only. Reports made on the laptop stay, with their PDFs.

**Plans after import:** without tiles the report prints "plan not prepared". The project screen therefore runs `ensureTiles` (`viewer/tiles.ts`) for each incomplete plan, with progress. Generate waits for it; leaving pauses it, and it resumes later.

## 4. Untrusted input

| Threat | Rule |
|---|---|
| Zip-slip | Entry names are never joined to a path. Only the four forms above, with canonical UUIDs (`ids::is_id`), are accepted; anything else refuses the archive |
| Size, bombs | Stored entries only; limits on file, entry count, JSON, plan and photo; reads stop at the limit; total extracted ≤ archive size |
| Ids | All references resolve inside the archive; ids owned by another project are refused |
| Versions | Newer format or schema → "Atualize a aplicação"; unknown older → refused |
| Rows | Same validators as the app: codes, template, scope, `seq_key`, unique numbers, positions, dates, one open visit, ≤ 3 photos, annotations |
| Files | PDF through `pdf::inspect_file` (one page, size from the file); JPEG type and dimensions checked before use; the zip's CRC |

- Export applies the **same limits**, so the app never makes an archive it cannot read.
- Each failure has a code with its own EN/PT text (`errors.ts`). A refused archive changes nothing.
- Remaining risk: `lopdf` parses a foreign PDF and a panic closes the app (`panic = "abort"`), as plan import can today. Tests include damaged PDFs.

## 5. Tests
- **Round trip**, every column equal: three visits (one open), closed, **reopened in a later visit** (`resolved_at` NULL, visit kept: still open, still "Reaberta · fechada na Visita N"), both scopes, gaps, freezes, annotations, a 3a observation with no photo. Same report text before and after.
- Rows still in the WAL are exported; the export freezes; the next delete leaves a gap.
- Must-fixes through the importer: a code with no fraction row → report, no reuse, lock.
- Codes on import, one test each: an invalid code (`A B`, `A{`, 17 characters) is refused; accented case variants (listed `Ático`, observations and freeze `ático`) become one sequence, and after deleting its last number the next one is not reused; the same variants with the same number are refused; a leading or trailing space (`" A"`, `"A "`) is refused.
- Substituir, Criar cópia, twice in a row; a failure injected after each step leaves the old project whole.
- Hostile archives: one test per row of section 4, plus truncated and bit-flipped files.
- Mutation checks: closed inferred from `resolved_visit_id`; no freeze on export; no counter fix; each limit; files removed before the commit.

## 6. Device checks
**Emulator:** B1 install over 8a, data intact. B2 export, Guardar to Downloads, Partilhar. B3 kill during export and behind the save dialog. B4 delete after export leaves a gap. B5 no space left. B6 360 px and large font, EN/PT.

**P30** (Martín, CI build): export a real project, time and size; Guardar and Partilhar to Drive; delete after export; **two visits**: visit 1 → export → visit 2 (resolve one, reopen one, add one) → export again.

## 7. Phone → Windows without a Windows machine

| Step | What it proves | What it does not |
|---|---|---|
| 1. A **synthetic** project exported by the real APK on the emulator, committed as a small test fixture; `windows-latest` imports it, compares every row and makes a report | A real Android archive works with Windows files and paths | The UI |
| 2. Windows-only tests: a plan or photo held open during Substituir, accents and spaces in the data folder, long paths | File locks and paths | WebView2 |
| 3. Both P30 archives imported in the desktop app on the Mac: import, prepare plans, report, then Substituir | The whole desktop flow with real data | Windows dialogs |
| 4. The friend's laptop, after the merge | All of it | (nothing left) |

- Step 1 runs in the existing Windows job, which already tests both crates. The P30 archives are client data: never committed, deleted from the Mac afterwards.
- **Technical checklist** (D-029's list): import dialog, preparing an A1 plan in WebView2, report, Substituir with a PDF open, upgrade from the preview build.
- **PT checklist for the friend**, plain text, no folder paths: export on the phone, move the file by Drive or cable, import, wait for the plans, make the report, compare three observations with the phone; repeat after a second visit with Substituir.
- Windows stays "pending preview" in D-035 and does not block the merge.

## 8. v0.2 super review (before merging 8b)
Starts when 8b is open, CI is green and the device checks are recorded. Martín starts the cloud review (`/code-review ultra <PR>`); the area reviews follow the v0.1 pattern (D-029), when he asks for them.
1. **Archive:** section 4, crash order, reopen rule, freeze, ids in a copy, no client data in the fixture.
2. **Whole app since v0.1:** data safety (migrations 2 to 4 on a copy of real data), visits and numbering, report and memory, Android files, Windows files, first-time tester in PT.
3. **Backlog triage:** each open item in plan §4 marked fix now, later or drop.

Each finding is checked against the code before any change; one commit and one regression test per fix; results in D-035. A finding that needs a migration stops the work. After the merge, the CI build goes to the friend as **v0.2**. Sprint exit: two real visits on one project, with the report made on the laptop.

---

# Commits, docs, gates
- **8a** (`sprint-8a`): this plan → must-fixes → estimate → UI → Windows guard → docs (**D-034**).
- **8b** (`sprint-8b`, from `main` after 8a): format and export → import → hostile-input tests → report history → commands and plugin → UI → prepare plans → Android fixture → version 0.2.0 → docs (**D-035**).
- Both: CHANGELOG, plan §3 and §4. 8b also notes in §0 that an export freezes numbers, to be told to the client.
- Gates: `pnpm check`, `pnpm test`, `cargo test --workspace --all-features`, clippy `-D warnings`, the three CI jobs, APK size recorded.

# Known limits
- One direction: laptop work on a project is lost on Substituir. Merging belongs to C1 (sync).
- The phone does not know which reports the laptop made, so an empty visit already named in a laptop report can still be cancelled on the phone.

---

# 8b progress (2026-12-28, temporary: remove when 8b is done)

**State:** nothing of the archive itself is written yet. All gates were green at 62e5c7b: Rust 231 passed, frontend 201 passed, `pnpm check`, clippy. No migration needed so far.

## Done
- **Groundwork** (62e5c7b), no behaviour visible to the user except a "no free space" message when a write finds the disk full:
  - `zip` ~7.2 without features; `serde_json` with `float_roundtrip` (without it a position may read back one digit off).
  - `error.rs`: `ArchiveProblem` and code `no_space`; texts in `errors.ts` and `i18n/`; `detail` passed on in `src-tauri/src/error.rs`.
  - `sequences::freeze_numbered` (every sequence with numbers); no test of its own yet, no caller yet.
  - `paths.rs`: `staging_archive`, `referenced_files`, `quarantine_unreferenced` (taken out of the startup sweep, which uses them).
  - Now `pub(crate)`: `check_date`, `check_attendees`, `check_pos`, and in `reports.rs` `write_via_part`, `part_of`, `purge_share_copies`, `touch`, `is_stamp`, `name_base`.

## In progress: format and export
- **Missing, all of it:** `crates/checkflat-core/src/archive/{mod,format,export,import}.rs` and `pub mod archive;` in `lib.rs`.
- **The action that did not run:** the session was cut off after `pub mod archive;` was added and before the module's files were written, so the crate did not compile (E0583). There is no record of the lost call itself. The line was taken out again for the groundwork commit; nothing else was lost.

## Next, in order
1. `format` and `export`, with round-trip, WAL and freeze tests. 2. `import`, with a failure and a kill after each step. 3. Hostile-input tests. 4. Report history (`pdfElsewhere`). 5. Commands and plugin (`sharePdf` accepts `.zip`). 6. UI. 7. Prepare plans. 8. Android fixture and the Windows tests. 9. Version 0.2.0. 10. Docs (D-035), emulator checks B1 to B6, mutation checks, PR, CI green, stop.

## Decisions made while building (design for steps 1 to 6, not built yet unless listed above)
- **`zip` ~7.2, not newer:** 7.4 needs Rust 1.88, 9.x needs 1.89; ours is 1.85.
- **Rows** are typed structs that refuse unknown fields; ids and `file_path` are not trusted from the file. A test compares the exported columns with `PRAGMA table_info`.
- **Read the manifest before checking entry names,** so a newer format says "Atualize a aplicação" and not "unexpected contents".
- **Export:** checks for limits and missing plan PDFs run before the freeze is committed, so a refused export fixes no numbers; the freeze is committed before the files are copied, so a kill can leave numbers fixed but never a file with loose ones. An unreadable photo counts as missing.
- **The export is written straight into the share cache** (`reports/<project>/<stamp>/<name>.zip`); Guardar and Partilhar both use that copy. Gone after the 24 h purge: `archive_gone`.
- **Proposed limits:** archive 2 GiB, 20,000 entries, JSON 64 MiB, plan 200 MiB, photo 10 MiB and 1600 px.
- **Import** takes the choice as new, replace or copy (the copy's name comes from the UI, translated). A failure before the commit removes the files it had placed.
- **Substituir** keeps the laptop's counters only for sequences frozen there: a counter that no report used would only leave a gap. This is narrower than "higher counters" in section 3.
- **"Newer on this computer"** means the local project row, or an observation also in the file, was changed later than the file's. Work done here before the phone's last change is not detected; the normal question already says it is replaced.
- **Phone report entries no longer in the file** go to the trash entry on Substituir; reports with a PDF here stay.
- **Checked in the plugin sources:** `tauri-plugin-fs` opens `content://` with mode `wt`, so an existing file should be truncated; to be confirmed on the emulator (B2).
