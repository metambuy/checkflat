//! Reading an archive (Sprint 8b, D-035). The file is **untrusted**: entry names are only compared
//! with the names built from validated ids, never joined to a path; every size has a limit that the
//! reads themselves enforce; every row passes the app's own rules ([`Rows::check`]); every plan and
//! photo is inspected before it is placed. A refused archive changes nothing.
//!
//! The order of an import keeps the project whole at any point, also when the app is killed:
//! 1. the files go in place, under names built from the ids (an identical file is kept, so its plan's
//!    tiles stay valid; the same id with other content is refused);
//! 2. when a project is replaced, its rows are saved in `projects/.trash/<id>-<stamp>/`;
//! 3. one transaction removes the old project and inserts every row;
//! 4. the report history is written, then files no row names any more go to that trash entry.
//!
//! Before the commit in 3 the old project is whole, and the startup sweep collects the extra files. A kill between 3 and 4 leaves the project whole, but without the reports
//! of the other device in its history; importing the file again brings them.
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use zip::result::ZipError;
use zip::{CompressionMethod, ZipArchive};

use super::format::{self, FractionRow, Manifest, Rows};
use crate::error::ArchiveProblem;
use crate::paths::{self, photo_file, plan_file, staging_archive, RelPath, SweepReport, PROJECTS_DIR, REPORTS_DIR, TMP_DIR, TRASH_DIR};
use crate::repo::projects;
use crate::{clock, ids, reports, CoreError, Result};

/// What to do with the project in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// It is not on this device: same ids, so a later archive can replace it.
    New,
    /// It is: the file's version takes its place.
    Replace,
    /// A separate project with new ids and this name.
    Copy { name: String },
}

/// What the user decides on, before anything is imported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    /// Names the staged copy for [`import`] and [`discard`].
    pub token: String,
    pub project_id: String,
    pub name: String,
    pub exported_at: String,
    pub counts: format::Counts,
    pub missing_photos: usize,
    /// The same project on this device, if it is here.
    pub existing: Option<Existing>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Existing {
    pub name: String,
    /// The project, or an observation the file also has, was changed here after the file's version.
    pub newer_here: bool,
}

/// Where an import is, for the tests that fail or stop it there.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    FilesPlaced,
    OldRowsSaved,
    BeforeCommit,
    Committed,
    HistoryWritten,
    OldFilesMoved,
}

fn staged_path(data_dir: &Path, token: &str) -> Result<PathBuf> {
    if !ids::is_id(token) {
        return Err(CoreError::Validation("invalid token".into()));
    }
    Ok(staging_archive(token).resolve(data_dir))
}

/// Copies the picked file to `tmp/<token>.zip`: what is checked is then what is imported, whatever
/// happens to the original. Nothing is left behind on an error.
pub fn stage(data_dir: &Path, source: impl Read) -> Result<String> {
    std::fs::create_dir_all(data_dir.join(TMP_DIR))?;
    let token = ids::new_id();
    let path = staged_path(data_dir, &token)?;
    let copied = (|| {
        let mut f = std::fs::File::create(&path)?;
        let n = std::io::copy(&mut source.take(format::MAX_ARCHIVE_BYTES + 1), &mut f)?;
        if n > format::MAX_ARCHIVE_BYTES {
            return Err(ArchiveProblem::TooLarge("archive".into()).into());
        }
        Ok(())
    })();
    if copied.is_err() {
        let _ = std::fs::remove_file(&path);
    }
    copied.map(|()| token)
}

/// Removes the staged copy (cancelled, refused or done). A missing one is fine.
pub fn discard(data_dir: &Path, token: &str) -> Result<()> {
    match std::fs::remove_file(staged_path(data_dir, token)?) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// An archive whose container, versions, entry list and rows have been checked. Its plans and photos
/// are checked as they are read ([`Archive::plan`], [`Archive::photo`]).
struct Archive {
    zip: ZipArchive<BufReader<std::fs::File>>,
    manifest: Manifest,
    rows: Rows,
}

fn unreadable(e: ZipError) -> CoreError {
    match e {
        // A wrong checksum and a file that ends too early are the archive's fault, not the disk's.
        ZipError::Io(e) => read_error(e),
        e => ArchiveProblem::Unreadable(e.to_string()).into(),
    }
}

fn read_error(e: std::io::Error) -> CoreError {
    use std::io::ErrorKind as K;
    match e.kind() {
        K::InvalidData | K::InvalidInput | K::UnexpectedEof | K::Other | K::Unsupported => ArchiveProblem::Unreadable(e.to_string()).into(),
        _ => e.into(),
    }
}

/// The end record of the file, exactly as the export writes it: at the very end, one disk, no comment,
/// the directory right before it. Returns the number of entries it declares, which the zip crate does
/// not compare with the names it keeps (a name listed twice would count once).
fn declared_entries(f: &mut std::fs::File, len: u64) -> Result<usize> {
    const END: u64 = 22;
    let bad = |why: &str| CoreError::from(ArchiveProblem::Unreadable(why.into()));
    if len < END {
        return Err(bad("too short"));
    }
    let mut b = [0u8; END as usize];
    f.seek(SeekFrom::Start(len - END))?;
    f.read_exact(&mut b)?;
    f.rewind()?;
    let u16_at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    if &b[..4] != b"PK\x05\x06" || u16_at(4) != 0 || u16_at(6) != 0 || u16_at(8) != u16_at(10) || u16_at(20) != 0 {
        return Err(bad("no end record"));
    }
    if u64::from(u32_at(12)) + u64::from(u32_at(16)) != len - END {
        return Err(bad("directory not where the end record says"));
    }
    Ok(usize::from(u16_at(10)))
}

impl Archive {
    fn open(path: &Path) -> Result<Archive> {
        let mut file = match std::fs::File::open(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(CoreError::NotFound),
            f => f?,
        };
        let len = file.metadata()?.len();
        if len > format::MAX_ARCHIVE_BYTES {
            return Err(ArchiveProblem::TooLarge("archive".into()).into());
        }
        let declared = declared_entries(&mut file, len)?;
        if declared > format::MAX_ENTRIES {
            return Err(ArchiveProblem::TooLarge("entries".into()).into());
        }
        let mut zip = ZipArchive::new(BufReader::new(file)).map_err(unreadable)?;
        // The versions first: a newer format may have entries this one does not know.
        let manifest = Manifest::parse(&read_entry(&mut zip, format::MANIFEST, format::MAX_JSON_BYTES)?)?;
        if zip.len() != declared {
            return Err(ArchiveProblem::UnexpectedEntry("a name twice".into()).into());
        }
        check_entries(&mut zip, len)?;

        let json = read_entry(&mut zip, format::PROJECT, format::MAX_JSON_BYTES)?;
        let mut rows: Rows = serde_json::from_slice(&json).map_err(|e| ArchiveProblem::Rows(format!("{}: {e}", format::PROJECT)))?;
        drop(json);
        rows.check()?;
        check_contents(&zip, &manifest, &rows)?;
        rows.canonicalize()?;
        Ok(Archive { zip, manifest, rows })
    }

    /// A plan's PDF, inspected, and its page size.
    fn plan(&mut self, id: &str) -> Result<(Vec<u8>, crate::pdf::PdfInfo)> {
        let bytes = read_entry(&mut self.zip, &format::plan_entry(id), format::MAX_PLAN_BYTES)?;
        let info = format::check_plan(&bytes)?;
        Ok((bytes, info))
    }

    fn photo(&mut self, id: &str) -> Result<Vec<u8>> {
        let bytes = read_entry(&mut self.zip, &format::photo_entry(id), format::MAX_PHOTO_BYTES)?;
        format::check_photo(&bytes)?;
        Ok(bytes)
    }

    /// The photos whose file is in the archive.
    fn photo_ids(&self) -> Vec<String> {
        let missing: HashSet<&String> = self.manifest.missing_photos.iter().collect();
        self.rows.photos.iter().map(|p| &p.id).filter(|id| !missing.contains(id)).cloned().collect()
    }
}

/// One entry, whole. The read stops past `max` whatever the header says; the zip crate compares the
/// checksum at the end.
fn read_entry(zip: &mut ZipArchive<BufReader<std::fs::File>>, name: &str, max: u64) -> Result<Vec<u8>> {
    let entry = zip.by_name(name).map_err(|e| match e {
        ZipError::FileNotFound => ArchiveProblem::Unreadable(format!("no {name}")).into(),
        e => unreadable(e),
    })?;
    let size = entry.size();
    if size > max {
        return Err(ArchiveProblem::TooLarge(name.to_string()).into());
    }
    let mut bytes = Vec::new();
    entry.take(max + 1).read_to_end(&mut bytes).map_err(read_error)?;
    if bytes.len() as u64 != size {
        return Err(ArchiveProblem::Unreadable(format!("{name} is not as long as it says")).into());
    }
    Ok(bytes)
}

/// Every entry: one of the four forms, stored, not encrypted, within its limit; all of them together
/// no larger than the file (entries that share bytes would be).
fn check_entries(zip: &mut ZipArchive<BufReader<std::fs::File>>, len: u64) -> Result<()> {
    let mut total: u64 = 0;
    for i in 0..zip.len() {
        let e = zip.by_index_raw(i).map_err(unreadable)?;
        let unexpected = || CoreError::from(ArchiveProblem::UnexpectedEntry(e.name().to_string()));
        let max = entry_limit(e.name_raw()).ok_or_else(unexpected)?;
        if e.compression() != CompressionMethod::Stored || e.encrypted() || e.compressed_size() != e.size() {
            return Err(unexpected());
        }
        if e.size() > max {
            return Err(ArchiveProblem::TooLarge(e.name().to_string()).into());
        }
        total = total.saturating_add(e.size());
    }
    if total > len {
        return Err(ArchiveProblem::Unreadable("entries overlap".into()).into());
    }
    Ok(())
}

/// The size limit of an entry with this name; `None` for a name the format does not have.
fn entry_limit(name: &[u8]) -> Option<u64> {
    let name = std::str::from_utf8(name).ok()?;
    if name == format::MANIFEST || name == format::PROJECT {
        return Some(format::MAX_JSON_BYTES);
    }
    let of = |dir: &str, ext: &str| name.strip_prefix(dir).and_then(|r| r.strip_suffix(ext)).is_some_and(ids::is_id);
    if of("plans/", ".pdf") {
        Some(format::MAX_PLAN_BYTES)
    } else if of("photos/", ".jpg") {
        Some(format::MAX_PHOTO_BYTES)
    } else {
        None
    }
}

/// The entries are exactly the files the rows name, less the photos the manifest says are missing.
fn check_contents(zip: &ZipArchive<BufReader<std::fs::File>>, manifest: &Manifest, rows: &Rows) -> Result<()> {
    let links = |what: &str| Err(ArchiveProblem::Links(what.into()).into());
    if manifest.counts != rows.counts() {
        return links("the manifest counts other rows");
    }
    let mut expected: HashSet<String> = rows.photos.iter().map(|p| format::photo_entry(&p.id)).collect();
    if !manifest.missing_photos.iter().all(|id| expected.remove(&format::photo_entry(id))) {
        return links("a missing photo that no row names, or twice");
    }
    expected.extend(rows.plans.iter().map(|p| format::plan_entry(&p.id)));
    expected.extend([format::MANIFEST.to_string(), format::PROJECT.to_string()]);
    if zip.len() != expected.len() || !zip.file_names().all(|n| expected.contains(n)) {
        return links("the files are not the ones the rows name");
    }
    Ok(())
}

/// Checks the whole staged archive, every file included, and says what it holds. Changes nothing.
pub fn preview(conn: &Connection, data_dir: &Path, token: &str) -> Result<Preview> {
    let mut archive = Archive::open(&staged_path(data_dir, token)?)?;
    for id in archive.rows.plans.iter().map(|p| p.id.clone()).collect::<Vec<_>>() {
        archive.plan(&id)?;
    }
    for id in archive.photo_ids() {
        archive.photo(&id)?;
    }
    let rows = &archive.rows;
    Ok(Preview {
        token: token.to_string(),
        project_id: rows.project.id.clone(),
        name: rows.project.name.clone(),
        exported_at: archive.manifest.exported_at.clone(),
        counts: rows.counts(),
        missing_photos: archive.manifest.missing_photos.len(),
        existing: existing(conn, rows)?,
    })
}

fn existing(conn: &Connection, rows: &Rows) -> Result<Option<Existing>> {
    let here: Option<(String, String)> =
        conn.query_row("SELECT name, updated_at FROM project WHERE id = ?1", [&rows.project.id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let Some((name, updated_at)) = here else { return Ok(None) };
    let newer = |here: &str, file: &str| clock::parse_iso(here) > clock::parse_iso(file);
    let mut newer_here = newer(&updated_at, &rows.project.updated_at);
    let mut stmt = conn.prepare("SELECT updated_at FROM observation WHERE id = ?1")?;
    for o in &rows.observations {
        if newer_here {
            break;
        }
        let at: Option<String> = stmt.query_row([&o.id], |r| r.get(0)).optional()?;
        newer_here = at.is_some_and(|at| newer(&at, &o.updated_at));
    }
    Ok(Some(Existing { name, newer_here }))
}

/// Imports the staged archive and returns the project's id. Everything is checked again: the preview
/// may be long past. Run it under the database lock to the end. The staged copy is removed on success.
pub fn import(conn: &Connection, data_dir: &Path, token: &str, choice: &Choice) -> Result<String> {
    import_with(conn, data_dir, token, choice, &mut |_| Ok(()))
}

/// [`import`] with a hook after each step, for the tests: an error there is a failure at that point, a
/// panic a kill.
#[doc(hidden)]
pub fn import_with(conn: &Connection, data_dir: &Path, token: &str, choice: &Choice, hook: &mut dyn FnMut(Step) -> Result<()>) -> Result<String> {
    let mut archive = Archive::open(&staged_path(data_dir, token)?)?;
    let here = existing(conn, &archive.rows)?.is_some();
    match choice {
        Choice::New if here => return Err(ArchiveProblem::Conflict("the project is already here".into()).into()),
        Choice::Replace if !here => return Err(ArchiveProblem::Conflict("the project is no longer here".into()).into()),
        _ => {}
    }

    // The rows to insert, and which id in the archive each file comes from.
    let mut rows = archive.rows.clone();
    let photo_ids = archive.photo_ids();
    let new_ids = match choice {
        Choice::Copy { name } => as_copy(&mut rows, name)?,
        _ => HashMap::new(),
    };
    let pid = rows.project.id.clone();
    check_owners(conn, &rows)?;
    let old = if *choice == Choice::Replace { Some(Rows::read(conn, &pid, reports::list(data_dir, &pid)?)?) } else { None };

    let mut undo = Undo { data_dir, pid: &pid, placed: Vec::new(), trash: None };
    let before_commit = (|| {
        let target = |id: &str| new_ids.get(id).cloned().unwrap_or_else(|| id.to_string());
        for (i, p) in archive.rows.plans.clone().iter().enumerate() {
            let (bytes, info) = archive.plan(&p.id)?;
            // The file decides the page size, as in the plan import (same order in both row sets).
            (rows.plans[i].width_pt, rows.plans[i].height_pt) = (info.width_pt, info.height_pt);
            undo.place(&plan_file(&pid, &target(&p.id)), &bytes)?;
        }
        for id in &photo_ids {
            let bytes = archive.photo(id)?;
            undo.place(&photo_file(&pid, &target(id)), &bytes)?;
        }
        hook(Step::FilesPlaced)?;
        if let Some(old) = &old {
            undo.save_old(old)?;
            hook(Step::OldRowsSaved)?;
            keep_local_numbers(&mut rows, old)?;
        }
        let tx = conn.unchecked_transaction()?;
        if old.is_some() {
            tx.execute("DELETE FROM project WHERE id = ?1", [&pid])?;
        }
        rows.insert(&tx)?;
        hook(Step::BeforeCommit)?;
        tx.commit()?;
        Ok(())
    })();
    if let Err(e) = before_commit {
        undo.run();
        return Err(e);
    }

    // The import has happened: from here on a problem is logged, and the next start's sweep collects
    // what is left behind.
    if let Err(e) = after_commit(conn, data_dir, &rows, old.as_ref(), undo.trash.as_deref(), hook) {
        log::warn!("import of {pid}: committed, but its last step failed: {e}");
    }
    drop(archive); // Windows cannot remove an open file
    if let Err(e) = discard(data_dir, token) {
        log::warn!("import: the staged copy could not be removed: {e}");
    }
    Ok(pid)
}

/// Gives every id in the rows a new one and the project its name; returns old → new. The new ids are
/// made in the order of the old: photos of one save share their time and sort by id.
fn as_copy(rows: &mut Rows, name: &str) -> Result<HashMap<String, String>> {
    let name = projects::clean_name(name)?;
    let mut old: BTreeSet<&String> = BTreeSet::from([&rows.project.id]);
    old.extend(rows.fractions.iter().map(|x| &x.id));
    old.extend(rows.plans.iter().map(|x| &x.id));
    old.extend(rows.visits.iter().map(|x| &x.id));
    old.extend(rows.observations.iter().map(|x| &x.id));
    old.extend(rows.photos.iter().map(|x| &x.id));
    old.extend(rows.reports.iter().filter_map(|r| r.visit.as_ref()).map(|v| &v.id));
    let new: HashMap<String, String> = old.into_iter().map(|id| (id.clone(), ids::new_id())).collect();

    let set = |id: &mut String| *id = new[id.as_str()].clone();
    set(&mut rows.project.id);
    rows.fractions.iter_mut().for_each(|x| set(&mut x.id));
    rows.plans.iter_mut().for_each(|x| set(&mut x.id));
    rows.visits.iter_mut().for_each(|x| set(&mut x.id));
    for o in &mut rows.observations {
        set(&mut o.id);
        set(&mut o.plan_id);
        o.created_visit_id.iter_mut().for_each(set);
        o.resolved_visit_id.iter_mut().for_each(set);
    }
    for p in &mut rows.photos {
        set(&mut p.id);
        set(&mut p.observation_id);
        p.visit_id.iter_mut().for_each(set);
    }
    rows.reports.iter_mut().filter_map(|r| r.visit.as_mut()).for_each(|v| set(&mut v.id));
    rows.project.name = name;
    rows.project.updated_at = clock::now_iso(); // first in the projects list, like a new project
    Ok(new)
}

/// No id of the archive may belong to another project here.
fn check_owners(conn: &Connection, rows: &Rows) -> Result<()> {
    fn check<'a>(conn: &Connection, pid: &str, sql: &str, all: impl Iterator<Item = &'a String>) -> Result<()> {
        let mut stmt = conn.prepare(sql)?;
        for id in all {
            let owner: Option<String> = stmt.query_row([id], |r| r.get(0)).optional()?;
            if owner.is_some_and(|o| o != pid) {
                return Err(ArchiveProblem::Conflict(format!("{id} belongs to another project")).into());
            }
        }
        Ok(())
    }
    let pid = &rows.project.id;
    check(conn, pid, "SELECT project_id FROM fraction WHERE id = ?1", rows.fractions.iter().map(|x| &x.id))?;
    check(conn, pid, "SELECT project_id FROM plan WHERE id = ?1", rows.plans.iter().map(|x| &x.id))?;
    check(conn, pid, "SELECT project_id FROM visit WHERE id = ?1", rows.visits.iter().map(|x| &x.id))?;
    check(conn, pid, "SELECT project_id FROM observation WHERE id = ?1", rows.observations.iter().map(|x| &x.id))?;
    check(
        conn,
        pid,
        "SELECT o.project_id FROM photo p JOIN observation o ON o.id = p.observation_id WHERE p.id = ?1",
        rows.photos.iter().map(|x| &x.id),
    )
}

/// Replacing a project keeps the freezes made here and, for those sequences, the higher counter: a
/// number printed in a report made here is not given out again. Only when both number the same way
/// (they do once a number is frozen). A counter of a sequence never reported here would only leave a gap.
fn keep_local_numbers(rows: &mut Rows, old: &Rows) -> Result<()> {
    if rows.project.seq_scope != old.project.seq_scope {
        return Ok(());
    }
    let mut old = old.clone();
    old.canonicalize()?; // its counters cover its numbers
    for z in &old.sequence_freezes {
        let same = |code: &str| code.to_lowercase() == z.seq_key.to_lowercase();
        if z.seq_key.is_empty() {
            rows.project.next_seq = rows.project.next_seq.max(old.project.next_seq);
        } else {
            let next_seq = old.fractions.iter().find(|f| same(&f.code)).map_or(1, |f| f.next_seq);
            match rows.fractions.iter_mut().find(|f| same(&f.code)) {
                Some(f) => f.next_seq = f.next_seq.max(next_seq),
                None => rows.fractions.push(FractionRow { id: ids::new_id(), code: z.seq_key.clone(), next_seq, created_at: clock::now_iso() }),
            }
        }
        if !rows.sequence_freezes.iter().any(|f| same(&f.seq_key)) {
            rows.sequence_freezes.push(z.clone());
        }
    }
    rows.canonicalize() // the added freezes take the listed spelling
}

/// What a failure before the commit takes back.
struct Undo<'a> {
    data_dir: &'a Path,
    pid: &'a str,
    placed: Vec<PathBuf>,
    /// `projects/.trash/<project_id>-<stamp>/`, when a project is replaced.
    trash: Option<PathBuf>,
}

impl Undo<'_> {
    fn place(&mut self, rel: &RelPath, bytes: &[u8]) -> Result<()> {
        let dest = rel.resolve(self.data_dir);
        match std::fs::symlink_metadata(&dest) {
            Ok(m) if m.is_file() && m.len() == bytes.len() as u64 && std::fs::read(&dest)? == bytes => return Ok(()),
            Ok(_) => return Err(ArchiveProblem::Conflict(format!("{rel} is here with other content")).into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        std::fs::create_dir_all(dest.parent().expect("a file in a project folder"))?;
        reports::write_via_part(&dest, &reports::part_of(&dest)?, |f| f.write_all(bytes))?;
        self.placed.push(dest);
        Ok(())
    }

    fn save_old(&mut self, old: &Rows) -> Result<()> {
        let entry = self.data_dir.join(PROJECTS_DIR).join(TRASH_DIR).join(format!("{}-{}", self.pid, clock::now_compact()));
        std::fs::create_dir_all(&entry)?;
        let dest = entry.join(format::PROJECT);
        self.trash = Some(entry);
        let json = serde_json::to_vec_pretty(old).map_err(|e| CoreError::Validation(e.to_string()))?;
        reports::write_via_part(&dest, &reports::part_of(&dest)?, |f| f.write_all(&json))?;
        Ok(())
    }

    fn run(&self) {
        for p in &self.placed {
            if let Err(e) = std::fs::remove_file(p) {
                log::warn!("import undone, but {} could not be removed: {e}", p.display());
            }
        }
        if let Some(entry) = &self.trash {
            if let Err(e) = std::fs::remove_dir_all(entry) {
                log::warn!("import undone, but {} could not be removed: {e}", entry.display());
            }
        }
        // The folders of a project that is not here; each goes only when empty.
        let dir = paths::project_dir(self.pid).resolve(self.data_dir);
        for d in [dir.join(paths::PLANS_DIR), dir.join(paths::PHOTOS_DIR), dir] {
            let _ = std::fs::remove_dir(d);
        }
    }
}

/// Step 4: the history gets the file's reports, whatever happens to the rest of this step; files that no
/// row names any more go to the trash entry, and so do the history's entries of the other device that
/// the file no longer has. Reports made here stay, with their PDFs.
fn after_commit(conn: &Connection, data_dir: &Path, rows: &Rows, old: Option<&Rows>, trash: Option<&Path>, hook: &mut dyn FnMut(Step) -> Result<()>) -> Result<()> {
    let pid = &rows.project.id;
    // The commit reaches the disk before any file of the old project moves (`synchronous = FULL`
    // syncs the WAL at each commit, D-036; the checkpoint also empties it).
    let flushed = if old.is_some() { conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);") } else { Ok(()) };
    let flushed = flushed.map_err(CoreError::from).and_then(|()| hook(Step::Committed));
    for r in &rows.reports {
        if let Err(e) = reports::adopt(data_dir, pid, r) {
            log::warn!("import of {pid}: report {} is not in the history: {e}", r.id);
        }
    }
    hook(Step::HistoryWritten)?;
    flushed?;
    if let (Some(old), Some(trash)) = (old, trash) {
        let root = data_dir.canonicalize()?;
        let mut report = SweepReport::default();
        let refs = paths::referenced_files(conn, &mut report)?;
        paths::quarantine_unreferenced(&root, pid, &refs, trash, &mut report);
        for r in old.reports.iter().filter(|r| !rows.reports.iter().any(|n| n.id == r.id)) {
            if reports::get(data_dir, pid, &r.id)?.is_some_and(|m| m.pdf_elsewhere) {
                let rel = reports::meta_file(pid, &r.id);
                let name = rel.as_str().rsplit('/').next().unwrap_or_default();
                paths::quarantine(&rel.resolve(data_dir), &trash.join(REPORTS_DIR).join(name), rel.as_str(), &mut report);
            }
        }
        for w in &report.warnings {
            log::warn!("import of {pid}: {w}");
        }
    }
    hook(Step::OldFilesMoved)
}
