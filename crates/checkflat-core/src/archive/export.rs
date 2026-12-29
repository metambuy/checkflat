//! Writing an archive (Sprint 8b, D-035). An export **freezes the project's numbers**: the laptop's
//! reports will print them, and this device would otherwise go on renumbering what a sent PDF names.
//!
//! The archive is written straight into the share cache, `<cache>/reports/<project_id>/<stamp>/`, with
//! the name the recipient sees: the FileProvider already serves that folder and the 24 h purge already
//! empties it. Guardar and Partilhar both hand out that one copy ([`exported`]).
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rusqlite::Connection;
use serde::Serialize;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::format::{self, Manifest, Rows};
use crate::error::ArchiveProblem;
use crate::paths::{photo_file, plan_file};
use crate::repo::projects;
use crate::repo::sequences::{self, FreezeSource};
use crate::repo::visits::check_date;
use crate::{clock, ids, reports, CoreError, Result};

const EXT: &str = ".zip";

/// A finished export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Exported {
    /// Names the export for [`exported`]; a [`clock::now_compact`] stamp.
    pub id: String,
    /// The file's name.
    pub name: String,
    pub bytes: u64,
    pub photos: usize,
    /// Photos whose file was missing or unreadable: listed in the manifest, not in the archive.
    pub missing_photos: usize,
}

/// Exports the project. `date` is the device's local date (`yyyy-mm-dd`), for the file name.
///
/// Run it under the database lock to the end, so no delete can slip in between the rows and the files.
/// Everything that can refuse the export (rows, limits, a plan's PDF) is checked before the freeze is
/// committed, so a refused export fixes no numbers. The freeze is committed before the files are
/// copied, so a kill can leave numbers fixed without a file, but never a file with loose numbers.
pub fn export(conn: &Connection, data_dir: &Path, project_id: &str, share_root: &Path, date: &str, app_version: &str) -> Result<Exported> {
    let date = check_date(date)?;
    // As D-010 asks of an export. The rows come through this connection, which sees the WAL anyway.
    if let Err(e) = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);") {
        log::warn!("export: checkpoint failed: {e}");
    }
    reports::purge_share_copies(share_root, SystemTime::now());

    let tx = conn.unchecked_transaction()?;
    let project = projects::get(&tx, project_id)?;
    sequences::freeze_numbered(&tx, &project, FreezeSource::Report)?;
    let history = reports::list(data_dir, project_id)?;
    let mut rows = Rows::read(&tx, project_id, history)?;
    // The history is a list of files: one entry that does not fit must not stop the project.
    rows.reports.retain(|r| r.check().inspect_err(|e| log::warn!("export: report {} left out: {e}", r.id)).is_ok());
    rows.check().map_err(not_exportable)?;
    let json = serde_json::to_vec(&rows).map_err(|e| ArchiveProblem::NotExportable(e.to_string()))?;
    check_sizes(data_dir, &rows, json.len() as u64)?;
    tx.commit()?;

    let id = clock::now_compact();
    let name = format!("{} - {date}{EXT}", reports::name_base(&project.name));
    let dir = share_root.join(project_id).join(&id);
    std::fs::create_dir_all(&dir)?;
    let dest = dir.join(&name);
    let mut missing = Vec::new();
    let written = reports::write_via_part(&dest, &reports::part_of(&dest)?, |f| {
        missing = write_zip(f, data_dir, &rows, &json, app_version)?;
        Ok(())
    });
    if let Err(e) = written {
        let _ = std::fs::remove_dir(&dir); // only when empty
        return Err(e.into());
    }
    let bytes = std::fs::metadata(&dest)?.len();
    Ok(Exported { id, name, bytes, photos: rows.photos.len() - missing.len(), missing_photos: missing.len() })
}

/// A row the importer would refuse: the project cannot be exported, whatever the detail.
fn not_exportable(e: CoreError) -> CoreError {
    match e {
        CoreError::Archive(p) => ArchiveProblem::NotExportable(p.to_string()).into(),
        other => other,
    }
}

/// The importer's limits, and every plan readable as the importer will read it.
fn check_sizes(data_dir: &Path, rows: &Rows, json: u64) -> Result<()> {
    let too_large = |what: &str| CoreError::from(ArchiveProblem::TooLarge(what.into()));
    if json > format::MAX_JSON_BYTES {
        return Err(too_large(format::PROJECT));
    }
    if rows.plans.len() + rows.photos.len() + 2 > format::MAX_ENTRIES {
        return Err(too_large("entries"));
    }
    let mut total = json;
    for p in &rows.plans {
        let path = plan_file(&rows.project.id, &p.id).resolve(data_dir);
        let len = match std::fs::metadata(&path) {
            Ok(m) if m.is_file() => m.len(),
            Ok(_) => return Err(ArchiveProblem::PlanMissing(p.title.clone()).into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(ArchiveProblem::PlanMissing(p.title.clone()).into()),
            Err(e) => return Err(e.into()),
        };
        if len > format::MAX_PLAN_BYTES {
            return Err(too_large("plan"));
        }
        format::check_plan(&std::fs::read(&path)?).map_err(not_exportable)?;
        total += len;
    }
    for p in &rows.photos {
        // A photo that is not there is a missing one, not an error.
        total += std::fs::metadata(photo_file(&rows.project.id, &p.id).resolve(data_dir)).map_or(0, |m| m.len());
    }
    // Headers and names: well under 512 bytes an entry; plus the manifest with its missing photos.
    total += (rows.plans.len() + rows.photos.len() + 2) as u64 * 512 + 4096;
    if total > format::MAX_ARCHIVE_BYTES {
        return Err(too_large("archive"));
    }
    Ok(())
}

/// Writes the entries; returns the ids of the photos left out. The manifest goes last, because only
/// then is it known which photos are missing (the reader finds entries by name).
fn write_zip(f: &mut std::fs::File, data_dir: &Path, rows: &Rows, json: &[u8], app_version: &str) -> io::Result<Vec<String>> {
    let pid = &rows.project.id;
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let mut zip = ZipWriter::new(f);
    for p in &rows.plans {
        zip.start_file(format::plan_entry(&p.id), options)?;
        io::copy(&mut std::fs::File::open(plan_file(pid, &p.id).resolve(data_dir))?, &mut zip)?;
    }
    let mut missing = Vec::new();
    for p in &rows.photos {
        let usable = std::fs::read(photo_file(pid, &p.id).resolve(data_dir)).map_err(CoreError::from).and_then(|b| format::check_photo(&b).map(|()| b));
        match usable {
            Ok(bytes) => {
                zip.start_file(format::photo_entry(&p.id), options)?;
                zip.write_all(&bytes)?;
            }
            Err(e) => {
                log::warn!("export: photo {} left out: {e}", p.id);
                missing.push(p.id.clone());
            }
        }
    }
    zip.start_file(format::PROJECT, options)?;
    zip.write_all(json)?;
    let manifest = Manifest {
        format: format::FORMAT,
        schema: format::SCHEMA,
        app_version: app_version.to_string(),
        exported_at: clock::now_iso(),
        counts: rows.counts(),
        missing_photos: missing.clone(),
    };
    zip.start_file(format::MANIFEST, options)?;
    zip.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
    zip.finish()?;
    Ok(missing)
}

/// The file of a finished export, for Guardar and Partilhar; its age starts again, so the purge
/// cannot take what another app was just handed. `archive_gone` once the purge has taken it.
pub fn exported(share_root: &Path, project_id: &str, export_id: &str) -> Result<PathBuf> {
    if !ids::is_id(project_id) || !reports::is_stamp(export_id) {
        return Err(CoreError::Validation("invalid export id".into()));
    }
    let found = std::fs::read_dir(share_root.join(project_id).join(export_id))
        .into_iter()
        .flatten()
        .flatten()
        .find(|e| e.file_name().to_string_lossy().ends_with(EXT) && e.file_type().is_ok_and(|t| t.is_file()));
    let path = found.ok_or(ArchiveProblem::ExportGone)?.path();
    if let Err(e) = reports::touch(&path) {
        log::warn!("could not refresh the age of {}: {e}", path.display());
    }
    Ok(path)
}
