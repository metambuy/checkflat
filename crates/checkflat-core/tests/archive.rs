//! Project archives (Sprint 8b, D-035): the round trip, the freeze, the import's choices, a failure or
//! a kill after each step, and files made to do harm. The same report before and after is tested in
//! the report crate (`tests/closed.rs`). `fixtures/android-0.2.0.zip` is a made-up project (drawn
//! plans and photos, no client data) exported by the 0.2.0 APK on the emulator.
mod common;

use std::io::{Cursor, Read, Write};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};

use checkflat_core::annotation::{Annotation, Shape};
use checkflat_core::archive::export::{export, exported, Exported};
use checkflat_core::archive::format::{self, Rows};
use checkflat_core::archive::import::{self, import, import_with, preview, Choice, Step};
use checkflat_core::models::{Observation, Plan};
use checkflat_core::photos::PhotoAnnotation;
use checkflat_core::refs::Scope;
use checkflat_core::repo::sequences::{self, FreezeSource};
use checkflat_core::repo::{fractions, observations, photos, plans, projects, visits};
use checkflat_core::reports::{self, NewReport, ReportVisit};
use checkflat_core::rusqlite::{params, Connection};
use checkflat_core::{db, ids, paths, pdf, CoreError, Result};
use serde_json::{json, Value};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const TEMPLATE: &str = "{PROJ}-{FRAC}-{SEQ:2}";
const DATE: &str = "2026-12-28";

/// A device: a data dir with its database, and a share cache.
struct Device {
    dir: tempfile::TempDir,
    conn: Connection,
}

impl Device {
    fn new() -> Device {
        let dir = tempfile::tempdir().unwrap();
        let conn = db::open(&dir.path().join("checkflat.db")).unwrap().conn;
        Device { dir, conn }
    }
    fn data(&self) -> &Path {
        self.dir.path()
    }
    fn share(&self) -> PathBuf {
        self.data().join("cache/reports")
    }
    /// The app is killed and started again, with its startup sweep.
    fn restart(self) -> Device {
        let Device { dir, conn } = self;
        drop(conn);
        let opened = db::open(&dir.path().join("checkflat.db")).unwrap();
        assert!(!opened.freshly_created);
        paths::sweep_orphans(&opened.conn, dir.path(), false).unwrap();
        Device { dir, conn: opened.conn }
    }
    fn rows(&self, pid: &str) -> Rows {
        Rows::read(&self.conn, pid, reports::list(self.data(), pid).unwrap()).unwrap()
    }
    fn export(&self, pid: &str) -> (Exported, PathBuf) {
        let e = export(&self.conn, self.data(), pid, &self.share(), DATE, "0.2.0").unwrap();
        let path = exported(&self.share(), pid, &e.id).unwrap();
        (e, path)
    }
    fn stage(&self, archive: &Path) -> String {
        import::stage(self.data(), std::fs::File::open(archive).unwrap()).unwrap()
    }
    fn import(&self, archive: &Path, choice: Choice) -> Result<String> {
        import(&self.conn, self.data(), &self.stage(archive), &choice)
    }
    /// Every file under `projects/` and `reports/`, except the trash, with its content.
    fn files(&self) -> Vec<(String, Vec<u8>)> {
        fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, Vec<u8>)>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    if e.file_name() != ".trash" {
                        walk(&p, root, out);
                    }
                } else {
                    let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                    out.push((rel, std::fs::read(&p).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.data().join("projects"), self.data(), &mut out);
        walk(&self.data().join("reports"), self.data(), &mut out);
        out.sort();
        out
    }
    fn trash(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.data().join("projects/.trash")).into_iter().flatten().flatten().map(|e| e.path()).collect()
    }
    fn create(&self, plan: &str, fraction: &str, text: &str) -> Observation {
        observations::create_observation(&self.conn, self.data(), plan, 0.123_456_789_012_345_6, 0.7, fraction, text, &[common::staged_photo(self.data())]).unwrap()
    }
}

fn add_plan(d: &Device, pid: &str, title: &str, w: f32) -> Plan {
    let s = plans::stage(d.data(), Cursor::new(pdf::make_pdf(&[(w, 1684.5)], 0))).unwrap();
    plans::import(&d.conn, d.data(), pid, &s.token, title).unwrap()
}

fn report(d: &Device, pid: &str, stamp: &str, visit: Option<ReportVisit>) {
    let new = NewReport {
        name: "Obra - Todas - 2026-12-20 - PT.pdf".into(),
        lang: "pt".into(),
        fractions: Some(vec!["A".into(), String::new()]),
        visit,
        pages: 3,
        created_at: "2026-12-20T10:00:00.000Z".into(),
    };
    reports::write_report(d.data(), pid, stamp, b"%PDF-report", new).unwrap();
}

struct Site {
    phone: Device,
    pid: String,
    plan: String,
    reopened: String,
}

const FROM_ANDROID: &[u8] = include_bytes!("fixtures/android-0.2.0.zip");

/// A laptop whose data folder has accents and spaces, and is so deep that the photos' and plans'
/// paths are over Windows' old limit of 260 characters (the database's is not: SQLite keeps to it).
fn deep_laptop() -> (tempfile::TempDir, PathBuf, Connection) {
    let dir = tempfile::tempdir().unwrap();
    let mut data = dir.path().to_path_buf();
    while data.as_os_str().len() < 175 {
        data.push("José Conceição (portátil)");
    }
    std::fs::create_dir_all(&data).unwrap();
    let conn = db::open(&data.join("checkflat.db")).unwrap().conn;
    (dir, data, conn)
}

/// Opened as a program that does not share the file does: on Windows nobody can then move, replace
/// or delete it (std's own `open` shares everything). Elsewhere an open file blocks nothing.
fn hold(p: &Path) -> std::fs::File {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 0x1;
        std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(p).unwrap()
    }
    #[cfg(not(windows))]
    std::fs::File::open(p).unwrap()
}

/// Three visits (the last open) with new, closed and reopened observations, a gap in a frozen
/// sequence, two plans, an annotation, an observation with no photo and a report.
fn site(scope: Scope) -> Site {
    let phone = Device::new();
    let c = &phone.conn;
    let pid = projects::create(c, "Edifício São João", "Rua 5, 7").unwrap().id;
    projects::update_ref_settings(c, &pid, "LAM", TEMPLATE, scope).unwrap();
    let plan = add_plan(&phone, &pid, "Piso 1", 2384.123).id;
    let plan2 = add_plan(&phone, &pid, "Piso 2", 842.0).id;
    fractions::add(c, &pid, "Vazia").unwrap();

    let v1 = visits::start(c, &pid, "2026-12-01", "Ana; Rui").unwrap();
    let a1 = phone.create(&plan, "A", "fissura");
    let a2 = phone.create(&plan2, "A", "voltou");
    let b1 = phone.create(&plan, "B", "humidade \u{1F4A7}\nlinha 2");
    phone.create(&plan, "", "sem fração");
    let photo = photos::list_for_observation(c, &a1.id).unwrap().remove(0);
    let shapes = Annotation::new(vec![Shape::Arrow { x1: 0.1, y1: 0.2, x2: 0.300_000_000_000_000_04, y2: 0.4 }]);
    observations::update_observation(c, phone.data(), &a1.id, "fissura", &[], &[], &[PhotoAnnotation { photo_id: photo.id, annotation: Some(shapes) }]).unwrap();
    observations::resolve(c, &a2.id).unwrap();
    visits::close(c, &v1.id).unwrap();

    let v2 = visits::start(c, &pid, "2026-12-10", "").unwrap();
    observations::reopen(c, &a2.id).unwrap();
    observations::resolve(c, &b1.id).unwrap();
    report(&phone, &pid, "20261210T100000000Z", Some(ReportVisit { id: v2.id.clone(), number: 2, date: "2026-12-10".into() }));
    sequences::freeze(c, &pid, [scope.seq_key("A")], FreezeSource::Report).unwrap();
    visits::close(c, &v2.id).unwrap();

    visits::start(c, &pid, "2026-12-20", "").unwrap();
    let gone = phone.create(&plan, "A", "a apagar");
    phone.create(&plan, "A", "depois do buraco");
    observations::delete_pin(c, phone.data(), &gone.id).unwrap();
    let seq = observations::peek_seq(c, &projects::get(c, &pid).unwrap(), scope, "B").unwrap();
    c.execute(
        "INSERT INTO observation(id, project_id, plan_id, fraction, seq, seq_key, x_norm, y_norm, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'B', ?4, ?5, 0, 1, '2026-10-01T00:00:00.000Z', '2026-10-01T00:00:00.000Z')",
        params![ids::new_id(), pid, plan, seq, scope.seq_key("B")],
    )
    .unwrap();
    Site { phone, pid, plan, reopened: a2.id }
}

/// Counters covered as an import leaves them (the hand-made row in [`site`] is not counted yet).
fn covered(mut r: Rows) -> Rows {
    r.canonicalize().unwrap();
    r
}

type Entries = Vec<(String, Vec<u8>)>;

fn entries(archive: &Path) -> Entries {
    let mut z = ZipArchive::new(std::fs::File::open(archive).unwrap()).unwrap();
    (0..z.len())
        .map(|i| {
            let mut e = z.by_index(i).unwrap();
            let mut b = Vec::new();
            e.read_to_end(&mut b).unwrap();
            (e.name().to_string(), b)
        })
        .collect()
}

fn zip_of(entries: &Entries) -> Vec<u8> {
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        z.start_file(name.as_str(), SimpleFileOptions::default().compression_method(CompressionMethod::Stored)).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn edit_json(entries: &mut Entries, name: &str, f: impl FnOnce(&mut Value)) {
    let e = entries.iter_mut().find(|(n, _)| n == name).unwrap();
    let mut v: Value = serde_json::from_slice(&e.1).unwrap();
    f(&mut v);
    e.1 = serde_json::to_vec(&v).unwrap();
}

/// What importing these bytes on a fresh device gives, after checking that a refusal changed nothing
/// and that the preview refuses the same way.
fn try_import(bytes: &[u8]) -> std::result::Result<(Device, String), &'static str> {
    let laptop = Device::new();
    let token = import::stage(laptop.data(), Cursor::new(bytes)).unwrap();
    let seen = preview(&laptop.conn, laptop.data(), &token).map(|_| ()).map_err(|e| e.code());
    match import(&laptop.conn, laptop.data(), &token, &Choice::New) {
        Ok(pid) => {
            assert_eq!(seen, Ok(()));
            Ok((laptop, pid))
        }
        Err(e) => {
            assert_eq!(seen, Err(e.code()), "the preview says the same: {e}");
            assert_eq!(common::count(&laptop.conn, "project"), 0);
            assert_eq!(laptop.files(), []);
            Err(e.code())
        }
    }
}

fn refused(entries: &Entries) -> &'static str {
    try_import(&zip_of(entries)).err().expect("the archive must be refused")
}

// --- round trip ---------------------------------------------------------------------------------

#[test]
fn every_column_travels() {
    let d = Device::new();
    let columns = |table: &str| -> Vec<String> {
        let mut s = d.conn.prepare(&format!("PRAGMA table_info({table})")).unwrap();
        let r = s.query_map([], |r| r.get::<_, String>("name")).unwrap().map(|c| c.unwrap()).collect();
        r
    };
    // Left out: rebuilt from the ids.
    let check = |table: &str, sent: &[&str], left_out: &[&str]| {
        let mut all: Vec<String> = sent.iter().chain(left_out).map(|s| s.to_string()).collect();
        let mut have = columns(table);
        all.sort();
        have.sort();
        assert_eq!(all, have, "{table}");
    };
    use format::*;
    check(ProjectRow::TABLE, ProjectRow::COLUMNS, &[]);
    check(FractionRow::TABLE, FractionRow::COLUMNS, &["project_id"]);
    check(PlanRow::TABLE, PlanRow::COLUMNS, &["project_id", "file_path"]);
    check(VisitRow::TABLE, VisitRow::COLUMNS, &["project_id"]);
    check(ObservationRow::TABLE, ObservationRow::COLUMNS, &["project_id"]);
    check(PhotoRow::TABLE, PhotoRow::COLUMNS, &["file_path"]);
    check(FreezeRow::TABLE, FreezeRow::COLUMNS, &["project_id"]);
}

#[test]
fn round_trip_in_both_scopes() {
    for scope in [Scope::Project, Scope::Fraction] {
        let s = site(scope);
        let (e, file) = s.phone.export(&s.pid);
        assert_eq!(e.name, "Edifício São João - 2026-12-28.zip");
        assert_eq!((e.bytes, e.missing_photos), (std::fs::metadata(&file).unwrap().len(), 0));

        let laptop = Device::new();
        let token = laptop.stage(&file);
        let p = preview(&laptop.conn, laptop.data(), &token).unwrap();
        assert_eq!((p.name.as_str(), p.project_id.as_str(), p.existing, p.missing_photos), ("Edifício São João", s.pid.as_str(), None, 0));
        assert_eq!((p.counts.plans, p.counts.visits, p.counts.photos), (2, 3, e.photos));
        assert_eq!(common::count(&laptop.conn, "project"), 0, "a preview imports nothing");

        assert_eq!(import(&laptop.conn, laptop.data(), &token, &Choice::New).unwrap(), s.pid);
        assert_eq!(covered(s.phone.rows(&s.pid)), laptop.rows(&s.pid));
        assert!(!laptop.data().join(format!("tmp/{token}.zip")).exists());

        // The same observations to the app: refs, visits, and the reopened one still open.
        let list = |d: &Device| observations::list_for_project(&d.conn, &s.pid).unwrap();
        assert_eq!(list(&s.phone), list(&laptop));
        let r = observations::get(&laptop.conn, &s.reopened).unwrap();
        assert_eq!((r.resolved_at, r.resolved_visit_number), (None, Some(1)), "still open, still closed once in visit 1");
        assert!(list(&laptop).iter().all(|o| !o.provisional), "exporting froze the numbers");
        assert_eq!(visits::open_for(&laptop.conn, &s.pid).unwrap().unwrap().number, 3);

        // The files, byte for byte; the report came without its PDF.
        let project_files = |d: &Device| d.files().into_iter().filter(|(n, _)| n.starts_with("projects/")).collect::<Vec<_>>();
        assert_eq!(project_files(&s.phone), project_files(&laptop));
        let history = reports::list(laptop.data(), &s.pid).unwrap();
        assert_eq!((history.len(), history[0].pdf_elsewhere, history[0].pages), (1, true, 3));

        // It all survives a restart.
        let before = laptop.files();
        let laptop = laptop.restart();
        assert_eq!(laptop.files(), before);
        assert!(laptop.trash().is_empty());
    }
}

#[test]
fn an_export_freezes_every_numbered_sequence_and_a_later_delete_leaves_a_gap() {
    let s = site(Scope::Fraction);
    assert_eq!(sequences::frozen_keys(&s.phone.conn, &s.pid).unwrap(), ["A"]);
    s.phone.export(&s.pid);
    assert_eq!(sequences::frozen_keys(&s.phone.conn, &s.pid).unwrap(), ["", "A", "B"], "not `Vazia`, which has no number");
    let b = observations::list_for_plan(&s.phone.conn, &s.plan).unwrap().into_iter().filter(|o| o.fraction == "B").collect::<Vec<_>>();
    observations::delete_pin(&s.phone.conn, s.phone.data(), &b[0].id).unwrap();
    assert_eq!(observations::get(&s.phone.conn, &b[1].id).unwrap().seq, 2);
    assert_eq!(s.phone.create(&s.plan, "B", "").seq, 3);
}

#[test]
fn rows_still_in_the_wal_are_exported() {
    let s = site(Scope::Project);
    // A reader with an open transaction keeps the checkpoint from finishing.
    let reader = Connection::open(s.phone.data().join("checkflat.db")).unwrap();
    reader.execute_batch("BEGIN; SELECT count(*) FROM observation;").unwrap();
    let _: i64 = reader.query_row("SELECT count(*) FROM observation", [], |r| r.get(0)).unwrap();
    s.phone.conn.pragma_update(None, "busy_timeout", 50).unwrap();
    let late = s.phone.create(&s.plan, "", "no WAL");
    let (_, file) = s.phone.export(&s.pid);
    let laptop = Device::new();
    laptop.import(&file, Choice::New).unwrap();
    assert_eq!(observations::get(&laptop.conn, &late.id).unwrap().description, "no WAL");
}

#[test]
fn a_missing_photo_is_counted_and_a_missing_plan_stops_the_export_before_the_freeze() {
    let s = site(Scope::Project);
    let mine = photos::list_for_observation(&s.phone.conn, &s.reopened).unwrap().remove(0);
    std::fs::remove_file(mine.file_path.resolve(s.phone.data())).unwrap();
    let (e, file) = s.phone.export(&s.pid);
    assert_eq!(e.missing_photos, 1);
    let laptop = Device::new();
    let token = laptop.stage(&file);
    assert_eq!(preview(&laptop.conn, laptop.data(), &token).unwrap().missing_photos, 1);
    import(&laptop.conn, laptop.data(), &token, &Choice::New).unwrap();
    assert_eq!(photos::list_for_observation(&laptop.conn, &s.reopened).unwrap().len(), 1, "the row stays");

    let s = site(Scope::Fraction);
    std::fs::remove_file(s.phone.data().join(format!("projects/{}/plans/{}.pdf", s.pid, s.plan))).unwrap();
    let err = export(&s.phone.conn, s.phone.data(), &s.pid, &s.phone.share(), DATE, "0.2.0").unwrap_err();
    assert!(matches!(&err, CoreError::Archive(p) if p.code() == "archive_plan_missing" && p.detail() == Some("Piso 1")), "{err}");
    assert_eq!(sequences::frozen_keys(&s.phone.conn, &s.pid).unwrap(), ["A"], "a refused export fixes nothing");
    assert!(!s.phone.share().join(&s.pid).exists());
}

#[test]
fn an_exported_file_is_found_by_its_ids_only() {
    let s = site(Scope::Project);
    let (e, _) = s.phone.export(&s.pid);
    let code = |p: &str, id: &str| exported(&s.phone.share(), p, id).unwrap_err().code();
    assert_eq!(code(&s.pid, "20200101T000000000Z"), "archive_gone");
    assert_eq!(code("..", &e.id), "validation");
    assert_eq!(code(&s.pid, "../x"), "validation");
}

// --- choices ------------------------------------------------------------------------------------

#[test]
fn new_and_replace_need_what_they_say() {
    let s = site(Scope::Project);
    let (_, file) = s.phone.export(&s.pid);
    let laptop = Device::new();
    assert_eq!(laptop.import(&file, Choice::Replace).unwrap_err().code(), "archive_conflict");
    laptop.import(&file, Choice::New).unwrap();
    let before = (laptop.rows(&s.pid), laptop.files());
    assert_eq!(laptop.import(&file, Choice::New).unwrap_err().code(), "archive_conflict");
    assert_eq!((laptop.rows(&s.pid), laptop.files()), before);
}

#[test]
fn replacing_takes_the_file_and_keeps_what_was_made_here() {
    let s = site(Scope::Fraction);
    let (_, first) = s.phone.export(&s.pid);
    let laptop = Device::new();
    laptop.import(&first, Choice::New).unwrap();

    // On the laptop: tiles, a report, an observation (its number is then in that report) and one in a
    // fraction the phone does not know; both get frozen by the report.
    let tiles = laptop.data().join(format!("projects/{}/plans/{}/tiles", s.pid, s.plan));
    std::fs::create_dir_all(&tiles).unwrap();
    std::fs::write(tiles.join("manifest.json"), b"{}").unwrap();
    report(&laptop, &s.pid, "20261221T100000000Z", None);
    let here = laptop.create(&s.plan, "B", "feita aqui");
    let only_here = laptop.create(&s.plan, "Só_aqui", "");
    sequences::freeze(&laptop.conn, &s.pid, ["B", "Só_aqui"], FreezeSource::Report).unwrap();
    let here_photo = photos::list_for_observation(&laptop.conn, &here.id).unwrap().remove(0).file_path;

    // On the phone: another visit's work, and its report deleted.
    let new = s.phone.create(&s.plan, "C", "segunda visita");
    reports::delete(s.phone.data(), &s.phone.share(), &s.pid, "20261210T100000000Z").unwrap();
    let (_, second) = s.phone.export(&s.pid);

    let token = laptop.stage(&second);
    let p = preview(&laptop.conn, laptop.data(), &token).unwrap();
    assert!(p.existing.unwrap().newer_here == (here.updated_at > new.updated_at));
    import(&laptop.conn, laptop.data(), &token, &Choice::Replace).unwrap();

    assert!(observations::get(&laptop.conn, &new.id).is_ok());
    assert!(matches!(observations::get(&laptop.conn, &here.id), Err(CoreError::NotFound)));
    assert!(tiles.join("manifest.json").exists(), "the same plan keeps its tiles");
    // Numbers printed here are not given out again.
    assert_eq!(laptop.create(&s.plan, "B", "").seq, here.seq + 1);
    assert_eq!(laptop.create(&s.plan, "só_AQUI", "").seq, only_here.seq + 1);
    // The report made here stays with its PDF; the phone's, deleted there, goes.
    let history = reports::list(laptop.data(), &s.pid).unwrap();
    assert_eq!(history.iter().map(|r| (r.id.as_str(), r.pdf_elsewhere)).collect::<Vec<_>>(), [("20261221T100000000Z", false)]);
    // What was replaced is in the trash for a week: the rows, the photo, the history entry.
    let trash = laptop.trash();
    assert_eq!(trash.len(), 1);
    let old: Rows = serde_json::from_slice(&std::fs::read(trash[0].join("project.json")).unwrap()).unwrap();
    assert!(old.observations.iter().any(|o| o.id == here.id));
    assert!(!here_photo.resolve(laptop.data()).exists());
    assert!(trash[0].join("photos").join(here_photo.as_str().rsplit('/').next().unwrap()).exists());
    assert!(trash[0].join(format!("reports/{}-20261210T100000000Z.json", s.pid)).exists());

    // The same file again changes nothing but the trash.
    let before = laptop.files();
    laptop.import(&second, Choice::Replace).unwrap();
    assert_eq!(laptop.files().len(), before.len() - 2, "only the two photos taken here since");
}

#[test]
fn the_preview_says_when_this_device_has_newer_work() {
    let s = site(Scope::Project);
    let (_, file) = s.phone.export(&s.pid);
    let laptop = Device::new();
    laptop.import(&file, Choice::New).unwrap();
    let newer = |d: &Device| preview(&d.conn, d.data(), &d.stage(&file)).unwrap().existing.unwrap().newer_here;
    assert!(!newer(&laptop));
    std::thread::sleep(std::time::Duration::from_millis(5));
    // An edit touches the observation, not the project.
    observations::move_pin(&laptop.conn, &s.reopened, 0.2, 0.2).unwrap();
    assert!(newer(&laptop));
}

#[test]
fn a_copy_has_ids_of_its_own_and_the_same_content() {
    let s = site(Scope::Fraction);
    // Three photos of one save share their time, so only their ids order them.
    let three: Vec<_> = (0..3).map(|_| common::staged_photo(s.phone.data())).collect();
    let many = observations::create_observation(&s.phone.conn, s.phone.data(), &s.plan, 0.1, 0.1, "Z", "três", &three).unwrap();
    let taken: Vec<String> = photos::list_for_observation(&s.phone.conn, &many.id).unwrap().into_iter().map(|p| p.id).collect();
    for (i, id) in taken.iter().enumerate() {
        let json = format!(r#"{{"v":1,"shapes":[{{"t":"arrow","x1":0.{i}5,"y1":0.1,"x2":0.5,"y2":0.5}}]}}"#);
        s.phone.conn.execute("UPDATE photo SET annotation_json = ?2 WHERE id = ?1", params![id, json]).unwrap();
    }
    let (_, file) = s.phone.export(&s.pid);
    let laptop = Device::new();
    laptop.import(&file, Choice::New).unwrap();
    let original = (laptop.rows(&s.pid), laptop.files());
    let copy = laptop.import(&file, Choice::Copy { name: "Edifício São João (cópia)".into() }).unwrap();
    assert_ne!(copy, s.pid);
    assert_eq!(projects::get(&laptop.conn, &copy).unwrap().name, "Edifício São João (cópia)");
    assert_eq!(laptop.rows(&s.pid), original.0, "the original is untouched");
    assert!(original.1.iter().all(|f| laptop.files().contains(f)));

    // No id is shared, also not in the report metadata; the content is the same.
    let (a, b) = (laptop.rows(&s.pid), laptop.rows(&copy));
    let text = serde_json::to_string(&b).unwrap();
    for id in a.visits.iter().map(|v| &v.id).chain(a.observations.iter().map(|o| &o.id)).chain(a.photos.iter().map(|p| &p.id)).chain(a.plans.iter().map(|p| &p.id)) {
        assert!(!text.contains(id.as_str()), "{id} is in the copy");
    }
    assert_eq!(b.reports[0].visit.as_ref().unwrap().id, b.visits[1].id);
    let refs = |p: &str| {
        let mut v: Vec<_> = observations::list_for_project(&laptop.conn, p).unwrap().into_iter().map(|o| (o.display_ref, o.description, o.resolved_visit_number)).collect();
        v.sort();
        v
    };
    assert_eq!(refs(&s.pid), refs(&copy));
    let shapes = |p: &str| {
        let o = observations::list_for_project(&laptop.conn, p).unwrap().into_iter().find(|o| o.fraction == "Z").unwrap();
        photos::list_for_observation(&laptop.conn, &o.id).unwrap().into_iter().map(|p| p.annotation_json.unwrap()).collect::<Vec<_>>()
    };
    assert_eq!(shapes(&s.pid), shapes(&copy), "photo order kept");

    // Later archives replace the original, not the copy; a second copy is a third project.
    laptop.import(&file, Choice::Replace).unwrap();
    assert_eq!(laptop.rows(&copy), b);
    laptop.import(&file, Choice::Copy { name: "Outra".into() }).unwrap();
    assert_eq!(common::count(&laptop.conn, "project"), 3);
    assert_eq!(laptop.import(&file, Choice::Copy { name: "  ".into() }).unwrap_err().code(), "validation");
}

#[test]
fn ids_of_another_project_are_refused() {
    let s = site(Scope::Project);
    let (_, file) = s.phone.export(&s.pid);
    let laptop = Device::new();
    laptop.import(&file, Choice::New).unwrap();
    let before = (laptop.rows(&s.pid), laptop.files());
    let mut e = entries(&file);
    edit_json(&mut e, "project.json", |v| v["project"]["id"] = json!(ids::new_id()));
    let token = import::stage(laptop.data(), Cursor::new(zip_of(&e))).unwrap();
    assert_eq!(import(&laptop.conn, laptop.data(), &token, &Choice::New).unwrap_err().code(), "archive_conflict");
    assert_eq!((laptop.rows(&s.pid), laptop.files()), before);
}

#[test]
fn the_same_id_with_another_content_is_refused() {
    let s = site(Scope::Project);
    let (_, file) = s.phone.export(&s.pid);
    let laptop = Device::new();
    laptop.import(&file, Choice::New).unwrap();
    let before = (laptop.rows(&s.pid), laptop.files());
    let mut e = entries(&file);
    e.iter_mut().find(|(n, _)| n.starts_with("photos/")).unwrap().1 = common::jpeg(70, 50);
    let token = import::stage(laptop.data(), Cursor::new(zip_of(&e))).unwrap();
    assert_eq!(import(&laptop.conn, laptop.data(), &token, &Choice::Replace).unwrap_err().code(), "archive_conflict");
    assert_eq!((laptop.rows(&s.pid), laptop.files()), before);
    assert!(laptop.trash().is_empty());
}

// --- a failure or a kill after each step --------------------------------------------------------

const STEPS: [Step; 6] = [Step::FilesPlaced, Step::OldRowsSaved, Step::BeforeCommit, Step::Committed, Step::HistoryWritten, Step::OldFilesMoved];

/// A laptop with the first archive, changed there, and the phone's second archive.
fn second_archive() -> (Site, Device, PathBuf) {
    let s = site(Scope::Fraction);
    let (_, first) = s.phone.export(&s.pid);
    let laptop = Device::new();
    laptop.import(&first, Choice::New).unwrap();
    laptop.create(&s.plan, "B", "feita aqui");
    report(&laptop, &s.pid, "20261221T100000000Z", None);
    s.phone.create(&s.plan, "C", "segunda visita");
    report(&s.phone, &s.pid, "20261222T100000000Z", None);
    let (_, second) = s.phone.export(&s.pid);
    (s, laptop, second)
}

fn stop_at(step: Step, kill: bool) -> impl FnMut(Step) -> Result<()> {
    move |s| {
        if s != step {
            return Ok(());
        }
        if kill {
            std::panic::resume_unwind(Box::new("killed")); // no message in the test output
        }
        Err(CoreError::Validation("injected".into()))
    }
}

#[test]
fn a_failure_or_kill_while_replacing_leaves_the_old_project_or_the_new_one_whole() {
    for step in STEPS {
        for kill in [false, true] {
            let (s, laptop, second) = second_archive();
            let old = (laptop.rows(&s.pid), laptop.files());
            let token = laptop.stage(&second);
            let mut hook = stop_at(step, kill);
            let result = std::panic::catch_unwind(AssertUnwindSafe(|| import_with(&laptop.conn, laptop.data(), &token, &Choice::Replace, &mut hook)));
            let what = format!("{step:?}, kill {kill}");
            let committed = matches!(step, Step::Committed | Step::HistoryWritten | Step::OldFilesMoved);
            match &result {
                Ok(r) => assert_eq!(r.is_ok(), committed, "{what}: a problem after the commit is not a failed import"),
                Err(_) => assert!(kill, "{what}"),
            }
            if !committed && !kill {
                assert_eq!((laptop.rows(&s.pid), laptop.files()), old, "{what}: undone at once");
                assert!(laptop.trash().is_empty(), "{what}");
            }
            let laptop = laptop.restart();
            if committed {
                let mut want = covered(s.phone.rows(&s.pid));
                let mut have = laptop.rows(&s.pid);
                (want.reports, have.reports) = (vec![], vec![]); // below
                // B was frozen here too (by the first import), so its number taken here is not reused.
                want.fractions.iter_mut().find(|f| f.code == "B").unwrap().next_seq += 1;
                assert_eq!(have, want, "{what}");
                // Only a kill before the history is written leaves the phone's new report out of it.
                let there = reports::get(laptop.data(), &s.pid, "20261222T100000000Z").unwrap().is_some();
                assert_eq!(there, !(kill && step == Step::Committed), "{what}: the phone's new report");
            } else {
                assert_eq!((laptop.rows(&s.pid), laptop.files()), old, "{what}: as before, after the sweep");
            }
            // Every file a row names is there, and the import can be done again.
            for p in &laptop.rows(&s.pid).photos {
                assert!(laptop.data().join(format!("projects/{}/photos/{}.jpg", s.pid, p.id)).exists(), "{what}");
            }
            laptop.import(&second, Choice::Replace).unwrap();
            assert!(reports::get(laptop.data(), &s.pid, "20261221T100000000Z").unwrap().is_some(), "{what}: the laptop's report stays");
            for id in ["20261210T100000000Z", "20261222T100000000Z"] {
                assert!(reports::get(laptop.data(), &s.pid, id).unwrap().unwrap().pdf_elsewhere, "{what}: {id} after importing again");
            }
        }
    }
}

#[test]
fn a_failure_or_kill_in_a_new_import_leaves_nothing_or_all() {
    let s = site(Scope::Project);
    let (_, file) = s.phone.export(&s.pid);
    for step in [Step::FilesPlaced, Step::BeforeCommit] {
        for kill in [false, true] {
            let laptop = Device::new();
            let token = laptop.stage(&file);
            let mut hook = stop_at(step, kill);
            let r = std::panic::catch_unwind(AssertUnwindSafe(|| import_with(&laptop.conn, laptop.data(), &token, &Choice::New, &mut hook)));
            assert!(!matches!(r, Ok(Ok(_))));
            if !kill {
                assert!(!laptop.data().join("projects").join(&s.pid).exists());
            }
            let laptop = laptop.restart();
            assert_eq!((common::count(&laptop.conn, "project"), laptop.files()), (0, vec![]));
            laptop.import(&file, Choice::New).unwrap();
        }
    }
}

// --- codes and counters -------------------------------------------------------------------------

/// Two observations in `ático` (numbers 1 and 2), whose fraction row says `Ático` when listed.
fn attic(listed: bool) -> Entries {
    let phone = Device::new();
    let pid = projects::create(&phone.conn, "P", "").unwrap().id;
    projects::update_ref_settings(&phone.conn, &pid, "", TEMPLATE, Scope::Fraction).unwrap();
    let plan = add_plan(&phone, &pid, "Piso", 500.0).id;
    visits::start(&phone.conn, &pid, "2026-12-01", "").unwrap();
    phone.create(&plan, "Ático", "1");
    phone.create(&plan, "Ático", "2");
    let (_, file) = phone.export(&pid);
    let mut e = entries(&file);
    edit_json(&mut e, "project.json", |v| {
        for o in v["observations"].as_array_mut().unwrap() {
            o["fraction"] = json!("ático");
            o["seq_key"] = json!("ático");
        }
        v["sequence_freezes"][0]["seq_key"] = json!("ático");
        if listed {
            v["fractions"][0]["next_seq"] = json!(1);
        } else {
            v["fractions"] = json!([]);
        }
    });
    e
}

#[test]
fn spellings_of_one_code_become_one_sequence_whose_numbers_are_not_reused() {
    for (listed, spelling) in [(true, "Ático"), (false, "ático")] {
        let (laptop, pid) = try_import(&zip_of(&attic(listed))).ok().unwrap();
        let rows = laptop.rows(&pid);
        assert_eq!((rows.fractions.len(), rows.fractions[0].code.as_str(), rows.fractions[0].next_seq), (1, spelling, 3));
        assert!(rows.observations.iter().all(|o| o.fraction == spelling && o.seq_key == spelling));
        assert_eq!(rows.sequence_freezes[0].seq_key, spelling);
        assert!(projects::get(&laptop.conn, &pid).unwrap().scope_locked);
        let last = rows.observations.iter().find(|o| o.seq == 2).unwrap();
        observations::delete_pin(&laptop.conn, laptop.data(), &last.id).unwrap();
        assert_eq!(laptop.create(&rows.plans[0].id, "ÁTICO", "").seq, 3, "listed: {listed}");
    }
}

#[test]
fn two_spellings_with_the_same_number_are_refused() {
    let mut e = attic(true);
    edit_json(&mut e, "project.json", |v| {
        v["observations"][0]["fraction"] = json!("Ático");
        v["observations"][0]["seq_key"] = json!("Ático");
        v["observations"][0]["seq"] = json!(2);
    });
    assert_eq!(refused(&e), "archive_numbers");
}

#[test]
fn invalid_codes_are_refused_wherever_they_are() {
    for bad in ["A B", "A{", "12345678901234567", " A", "A ", "A\u{7}"] {
        for place in 0..3 {
            let mut e = attic(true);
            edit_json(&mut e, "project.json", |v| match place {
                0 => v["fractions"][0]["code"] = json!(bad),
                1 => {
                    v["observations"][0]["fraction"] = json!(bad);
                    v["observations"][0]["seq_key"] = json!(bad);
                }
                _ => v["sequence_freezes"][0]["seq_key"] = json!(bad),
            });
            assert_eq!(refused(&e), "archive_code", "{bad:?} in place {place}");
        }
    }
}

// --- hostile files ------------------------------------------------------------------------------

fn good() -> Entries {
    let s = site(Scope::Fraction);
    let (_, file) = s.phone.export(&s.pid);
    entries(&file)
}

#[test]
fn the_rebuilt_archive_is_accepted_as_it_is() {
    assert!(try_import(&zip_of(&good())).is_ok(), "or the refusals below would prove nothing");
}

#[test]
fn versions_are_judged_before_anything_else() {
    let with = |field: &str, n: u32| {
        let mut e = good();
        edit_json(&mut e, "manifest.json", |v| {
            v[field] = json!(n);
            v["somethingNew"] = json!(true);
        });
        e.push(("extras/new.bin".into(), vec![1]));
        refused(&e)
    };
    assert_eq!(with("format", 2), "archive_too_new");
    assert_eq!(with("schema", 5), "archive_too_new");
    assert_eq!(with("format", 0), "archive_unknown_version");
    assert_eq!(with("schema", 3), "archive_unknown_version");
}

#[test]
fn only_the_formats_entry_names_are_accepted() {
    let id = ids::new_id();
    for name in [
        "../evil.pdf".to_string(),
        "/etc/passwd".into(),
        "C:\\evil.pdf".into(),
        format!("plans/../{id}.pdf"),
        format!("plans/{}.pdf", id.to_uppercase()),
        format!("plans\\{id}.pdf"),
        format!("plans/{id}.exe"),
        format!("photos/{id}.thumb.jpg"),
        "plans/".into(),
        "notes.txt".into(),
    ] {
        let mut e = good();
        e.push((name.clone(), b"x".to_vec()));
        assert_eq!(refused(&e), "archive_unexpected_entry", "{name:?}");
    }
    // A right name that no row names, and a file that is not there.
    let mut e = good();
    e.push((format!("photos/{id}.jpg"), common::jpeg(8, 8)));
    assert_eq!(refused(&e), "archive_links");
    let mut e = good();
    e.retain(|(n, _)| !n.starts_with("plans/"));
    assert_eq!(refused(&e), "archive_links");
}

#[test]
fn a_name_listed_twice_a_compressed_an_encrypted_and_an_overlong_entry_are_refused() {
    let e = good();
    let bytes = zip_of(&e);
    let find = |b: &[u8], sig: &[u8], name: &str| {
        // The record of this entry: its signature, then its name at a fixed distance.
        let at = if sig[2] == 1 { 46 } else { 30 };
        (0..b.len() - at - name.len()).find(|&i| b[i..].starts_with(sig) && b[i + at..].starts_with(name.as_bytes())).unwrap()
    };
    const CENTRAL: &[u8] = b"PK\x01\x02";
    let photos: Vec<&String> = e.iter().map(|(n, _)| n).filter(|n| n.starts_with("photos/")).collect();

    let mut twice = bytes.clone();
    let at = find(&bytes, CENTRAL, photos[1]);
    twice[at + 46..at + 46 + photos[0].len()].copy_from_slice(photos[0].as_bytes());
    assert_eq!(try_import(&twice).err(), Some("archive_unexpected_entry"));

    let mut deflated = bytes.clone();
    deflated[find(&bytes, CENTRAL, photos[0]) + 10] = 8;
    assert_eq!(try_import(&deflated).err(), Some("archive_unexpected_entry"));

    let mut encrypted = bytes.clone();
    encrypted[find(&bytes, CENTRAL, photos[0]) + 8] |= 1;
    assert_eq!(try_import(&encrypted).err(), Some("archive_unexpected_entry"));

    // A photo that claims 11 MB; then one that claims less than the limit but more than the file has.
    for (claim, code) in [(11u32 * 1024 * 1024, "archive_too_large"), (9 * 1024 * 1024, "archive_unreadable")] {
        let mut long = bytes.clone();
        let at = find(&bytes, CENTRAL, photos[0]);
        long[at + 20..at + 24].copy_from_slice(&claim.to_le_bytes());
        long[at + 24..at + 28].copy_from_slice(&claim.to_le_bytes());
        assert_eq!(try_import(&long).err(), Some(code));
    }
}

#[test]
fn damaged_files_are_refused() {
    let e = good();
    let bytes = zip_of(&e);
    assert_eq!(try_import(b"").err(), Some("archive_unreadable"));
    assert_eq!(try_import(b"not a zip, but long enough to hold an end record").err(), Some("archive_unreadable"));
    assert_eq!(try_import(&zip_of(&vec![("word/document.xml".into(), b"<x/>".to_vec())])).err(), Some("archive_unreadable"));
    for cut in [1, 21, 22, bytes.len() / 2, bytes.len() - 10] {
        assert_eq!(try_import(&bytes[..bytes.len() - cut]).err(), Some("archive_unreadable"), "cut by {cut}");
    }
    let mut trailing = bytes.clone();
    trailing.extend_from_slice(b"more");
    assert_eq!(try_import(&trailing).err(), Some("archive_unreadable"));
    // One bit in the content of a photo, a plan and the rows: the checksum finds it.
    for (_, content) in e.iter().filter(|(n, _)| n != "manifest.json") {
        let at = bytes.windows(content.len()).position(|w| w == content).unwrap() + content.len() / 2;
        let mut flipped = bytes.clone();
        flipped[at] ^= 1;
        assert_eq!(try_import(&flipped).err(), Some("archive_unreadable"));
    }
}

/// Every single damaged byte is refused or harmless, never a panic (which would close the app).
#[test]
fn no_flipped_byte_in_the_directory_panics() {
    let bytes = zip_of(&attic(true));
    let directory = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    for at in directory..bytes.len() {
        for bit in [0x01, 0x80] {
            let mut b = bytes.clone();
            b[at] ^= bit;
            let _ = try_import(&b);
        }
    }
}

#[test]
fn plans_and_photos_are_inspected() {
    let swap = |dir: &str, bytes: Vec<u8>| {
        let mut e = good();
        e.iter_mut().find(|(n, _)| n.starts_with(dir)).unwrap().1 = bytes;
        refused(&e)
    };
    assert_eq!(swap("plans/", b"hello".to_vec()), "archive_bad_file");
    assert_eq!(swap("plans/", pdf::make_pdf(&[(100.0, 100.0), (100.0, 100.0)], 0)), "archive_bad_file");
    let whole = pdf::make_pdf(&[(100.0, 100.0)], 0);
    assert_eq!(swap("plans/", whole[..whole.len() / 2].to_vec()), "archive_bad_file");
    assert_eq!(swap("photos/", b"\xFF\xD8\xFF".to_vec()), "archive_bad_file");
    assert_eq!(swap("photos/", b"\x89PNG\r\n\x1a\n".to_vec()), "archive_bad_file");
    assert_eq!(swap("photos/", common::jpeg(1601, 10)), "archive_bad_file");
    assert_eq!(swap("photos/", vec![0; format::MAX_PHOTO_BYTES as usize + 1]), "archive_too_large");
}

#[test]
fn the_page_size_comes_from_the_file() {
    let mut e = good();
    edit_json(&mut e, "project.json", |v| v["plans"][0]["width_pt"] = json!(1.0));
    let (laptop, pid) = try_import(&zip_of(&e)).ok().unwrap();
    assert!(laptop.rows(&pid).plans.iter().all(|p| p.width_pt > 800.0));
}

#[test]
#[allow(clippy::type_complexity)] // a table: what, the code, the edit
fn rows_the_app_would_not_make_are_refused() {
    let edits: Vec<(&str, &str, Box<dyn Fn(&mut Value)>)> = vec![
        ("an unknown field", "archive_rows", Box::new(|v| v["project"]["file_path"] = json!("../x"))),
        ("an unknown table", "archive_rows", Box::new(|v| v["setting"] = json!([]))),
        ("a missing column", "archive_rows", Box::new(|v| drop(v["project"].as_object_mut().unwrap().remove("name")))),
        ("no name", "archive_rows", Box::new(|v| v["project"]["name"] = json!("  "))),
        ("a project code", "archive_rows", Box::new(|v| v["project"]["code"] = json!("L M"))),
        ("a template", "archive_rows", Box::new(|v| v["project"]["ref_template"] = json!("{SEQ:99}"))),
        ("a template without the fraction", "archive_rows", Box::new(|v| v["project"]["ref_template"] = json!("{SEQ:2}"))),
        ("a scope", "archive_rows", Box::new(|v| v["project"]["seq_scope"] = json!("plan"))),
        ("the other scope", "archive_rows", Box::new(|v| v["project"]["seq_scope"] = json!("project"))),
        ("a counter", "archive_rows", Box::new(|v| v["project"]["next_seq"] = json!(0))),
        ("a counter that overflows", "archive_rows", Box::new(|v| v["fractions"][0]["next_seq"] = json!(i64::MAX))),
        ("a fraction twice", "archive_rows", Box::new(|v| v["fractions"][1]["code"] = json!(v["fractions"][0]["code"].as_str().unwrap().to_lowercase()))),
        ("an empty listed fraction", "archive_rows", Box::new(|v| v["fractions"][0]["code"] = json!(""))),
        ("a plan title", "archive_rows", Box::new(|v| v["plans"][0]["title"] = json!(""))),
        ("a plan size", "archive_rows", Box::new(|v| v["plans"][0]["height_pt"] = json!(-1.0))),
        ("a visit date", "archive_rows", Box::new(|v| v["visits"][0]["date"] = json!("2026-02-30"))),
        ("a visit number twice", "archive_rows", Box::new(|v| v["visits"][0]["number"] = json!(2))),
        ("two open visits", "archive_rows", Box::new(|v| v["visits"][0]["closed_at"] = Value::Null)),
        ("attendees", "archive_rows", Box::new(|v| v["visits"][0]["attendees"] = json!("x".repeat(501)))),
        ("a language", "archive_rows", Box::new(|v| v["visits"][0]["report_lang"] = json!("fr"))),
        ("a time", "archive_rows", Box::new(|v| v["observations"][0]["created_at"] = json!("yesterday"))),
        ("another zone", "archive_rows", Box::new(|v| v["observations"][0]["updated_at"] = json!("2026-12-01T10:00:00+01:00"))),
        ("a closing time", "archive_rows", Box::new(|v| v["observations"][0]["resolved_at"] = json!(""))),
        ("a position", "archive_rows", Box::new(|v| v["observations"][0]["x_norm"] = json!(1.01))),
        ("a number", "archive_rows", Box::new(|v| v["observations"][0]["seq"] = json!(0))),
        ("a sequence", "archive_rows", Box::new(|v| v["observations"][0]["seq_key"] = json!("B"))),
        ("a freeze source", "archive_rows", Box::new(|v| v["sequence_freezes"][0]["source"] = json!("me"))),
        ("an annotation", "archive_rows", Box::new(|v| v["photos"][0]["annotation_json"] = json!("{\"v\":1,\"shapes\":[{\"t\":\"arrow\",\"x1\":9,\"y1\":0,\"x2\":0,\"y2\":0}]}"))),
        ("a report name", "archive_rows", Box::new(|v| v["reports"][0]["name"] = json!("../../x.pdf"))),
        ("a report id", "archive_rows", Box::new(|v| v["reports"][0]["id"] = json!("../x"))),
        ("a report language", "archive_rows", Box::new(|v| v["reports"][0]["lang"] = json!("../"))),
        (
            "a number twice",
            "archive_numbers",
            Box::new(|v| {
                let first = v["observations"][0].clone();
                v["observations"][1]["seq"] = first["seq"].clone();
                v["observations"][1]["seq_key"] = first["seq_key"].clone();
                v["observations"][1]["fraction"] = first["fraction"].clone();
            }),
        ),
        ("a project id", "archive_links", Box::new(|v| v["project"]["id"] = json!("../../x"))),
        ("a plan id", "archive_links", Box::new(|v| v["plans"][0]["id"] = json!("../../x"))),
        ("an id twice", "archive_links", Box::new(|v| v["observations"][1]["id"] = v["observations"][0]["id"].clone())),
        ("another plan", "archive_links", Box::new(|v| v["observations"][0]["plan_id"] = json!(ids::new_id()))),
        ("another visit", "archive_links", Box::new(|v| v["observations"][0]["created_visit_id"] = json!(ids::new_id()))),
        ("another closing visit", "archive_links", Box::new(|v| v["observations"][0]["resolved_visit_id"] = json!(ids::new_id()))),
        ("a photo of nothing", "archive_links", Box::new(|v| v["photos"][0]["observation_id"] = json!(ids::new_id()))),
        ("a photo's visit", "archive_links", Box::new(|v| v["photos"][0]["visit_id"] = json!(ids::new_id()))),
        ("a report's visit", "archive_links", Box::new(|v| v["reports"][0]["visit"]["id"] = json!("x"))),
        ("fewer rows than counted", "archive_links", Box::new(|v| drop(v["observations"].as_array_mut().unwrap().pop()))),
    ];
    let base = good();
    for (what, code, edit) in edits {
        let mut e = base.clone();
        edit_json(&mut e, "project.json", |v| edit(v));
        assert_eq!(refused(&e), code, "{what}");
    }
}

#[test]
fn four_photos_in_an_observation_are_refused() {
    let mut e = good();
    let mut ids = Vec::new();
    edit_json(&mut e, "project.json", |v| {
        let photos = v["photos"].as_array_mut().unwrap();
        let to = photos[0]["observation_id"].clone();
        for p in photos.iter_mut().take(4) {
            p["observation_id"] = to.clone();
            ids.push(p["id"].clone());
        }
    });
    assert_eq!(ids.len(), 4);
    assert_eq!(refused(&e), "archive_rows");
}

#[test]
fn a_missing_photo_must_be_one_of_the_rows() {
    let mut e = good();
    edit_json(&mut e, "manifest.json", |v| v["missingPhotos"] = json!([ids::new_id()]));
    assert_eq!(refused(&e), "archive_links");
}

#[test]
fn limits_hold_at_their_edge() {
    assert_eq!(format::check_photo(&vec![0; format::MAX_PHOTO_BYTES as usize + 1]).unwrap_err().code(), "archive_too_large");
    assert!(format::check_photo(&common::jpeg(1600, 1600)).is_ok());
    assert_eq!(format::check_plan(&vec![0; format::MAX_PLAN_BYTES as usize + 1]).unwrap_err().code(), "archive_too_large");
    // More entries than the limit: the end record says so, and nothing else is read.
    let many: Entries = (0..=format::MAX_ENTRIES).map(|i| (format!("{i}"), vec![])).collect();
    assert_eq!(refused(&many), "archive_too_large");
    // A project.json over the limit.
    let mut e = good();
    e.iter_mut().find(|(n, _)| n == "project.json").unwrap().1 = vec![b' '; format::MAX_JSON_BYTES as usize + 1];
    assert_eq!(refused(&e), "archive_too_large");
}

/// A sparse file, so it takes no space (NTFS would allocate it).
#[cfg(unix)]
#[test]
fn an_archive_over_the_limit_is_not_read() {
    let d = Device::new();
    let token = import::stage(d.data(), Cursor::new(b"")).unwrap();
    let f = std::fs::File::options().write(true).open(d.data().join(format!("tmp/{token}.zip"))).unwrap();
    f.set_len(format::MAX_ARCHIVE_BYTES + 1).unwrap();
    assert_eq!(preview(&d.conn, d.data(), &token).unwrap_err().code(), "archive_too_large");
}

#[test]
fn a_token_is_an_id() {
    let d = Device::new();
    for bad in ["", "../checkflat", "x"] {
        assert_eq!(preview(&d.conn, d.data(), bad).unwrap_err().code(), "validation");
        assert_eq!(import::discard(d.data(), bad).unwrap_err().code(), "validation");
    }
    let missing = ids::new_id();
    assert_eq!(preview(&d.conn, d.data(), &missing).unwrap_err().code(), "not_found");
    import::discard(d.data(), &missing).unwrap();
}

// ---- A real Android archive, and Windows' file rules (run by the `windows-latest` job) ----

#[test]
fn an_archive_from_the_android_app_is_imported_whole() {
    let (_dir, data, conn) = deep_laptop();
    let token = import::stage(&data, FROM_ANDROID).unwrap();
    let p = preview(&conn, &data, &token).unwrap();
    assert_eq!((p.name.as_str(), p.missing_photos, p.existing.is_none()), ("Edifício Exemplo", 0, true));
    let pid = import(&conn, &data, &token, &Choice::New).unwrap();

    // Every row, against the archive's own JSON.
    let mut zip = ZipArchive::new(Cursor::new(FROM_ANDROID)).unwrap();
    let sent: Rows = serde_json::from_reader(zip.by_name("project.json").unwrap()).unwrap();
    let here = Rows::read(&conn, &pid, reports::list(&data, &pid).unwrap()).unwrap();
    assert_eq!(serde_json::to_value(&here).unwrap(), serde_json::to_value(&sent).unwrap());
    // And against what was entered on the emulator, so an empty file cannot pass.
    let found: Vec<_> = here.observations.iter().map(|o| (o.fraction.as_str(), o.seq, o.description.as_str(), o.resolved_at.is_some())).collect();
    for o in [("Ático", 1, "Fissura no teto", false), ("Ático", 4, "Rodapé solto", false), ("R/C", 1, "Humidade na parede", true), ("", 1, "Porta da entrada sem batente", false)] {
        assert!(found.contains(&o), "{o:?} in {found:?}");
    }
    assert_eq!((here.plans.len(), here.visits.len(), found.len(), here.photos.len(), here.reports.len()), (2, 3, 7, 8, 1));

    // Every file, byte for byte.
    let mut longest = 0;
    for (sub, ids) in [("plans", here.plans.iter().map(|p| &p.id).collect::<Vec<_>>()), ("photos", here.photos.iter().map(|p| &p.id).collect())] {
        for id in ids {
            let name = format!("{sub}/{id}.{}", if sub == "plans" { "pdf" } else { "jpg" });
            let mut bytes = Vec::new();
            zip.by_name(&name).unwrap().read_to_end(&mut bytes).unwrap();
            let file = data.join("projects").join(&pid).join(&name);
            longest = longest.max(file.as_os_str().len());
            assert_eq!(std::fs::read(&file).unwrap(), bytes, "{name}");
        }
    }
    assert!(longest > 260, "{longest}");
}

#[test]
fn files_held_open_do_not_stop_a_replace() {
    let s = site(Scope::Fraction);
    let (_, first) = s.phone.export(&s.pid);
    let laptop = Device::new();
    laptop.import(&first, Choice::New).unwrap();
    let here = laptop.create(&s.plan, "B", "feita aqui");
    let only_here = photos::list_for_observation(&laptop.conn, &here.id).unwrap().remove(0).file_path.resolve(laptop.data());
    let files = laptop.data().join("projects").join(&s.pid);
    let shared = std::fs::read_dir(files.join("photos")).unwrap().flatten().map(|e| e.path()).find(|p| *p != only_here && p.extension().is_some_and(|x| x == "jpg")).unwrap();

    // The plan and a photo that stay, and a photo that has to go.
    let held = [hold(&files.join("plans").join(format!("{}.pdf", s.plan))), hold(&shared), hold(&only_here)];
    s.phone.create(&s.plan, "C", "segunda visita");
    let (_, second) = s.phone.export(&s.pid);
    laptop.import(&second, Choice::Replace).unwrap();
    assert!(laptop.rows(&s.pid).observations.iter().any(|o| o.description == "segunda visita"));
    assert_eq!(only_here.exists(), cfg!(windows), "Windows keeps a held file where it is");
    drop(held);

    // What could not be moved goes with the next start's sweep.
    let laptop = laptop.restart();
    assert!(!only_here.exists() && shared.exists());
    assert_eq!(laptop.rows(&s.pid).photos.len(), s.phone.rows(&s.pid).photos.len());
}
