//! The originals the Android plugin leaves in the app cache: what the camera wrote (`captures/`) and
//! the copies of what was picked (`picks/`). The app keeps a processed copy of each photo it uses
//! (`photos::stage`), so an original is only needed until then; it still carries the full EXIF, GPS
//! included. The shared copies (`reports/`) are [`crate::reports::purge_share_copies`]'s.
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const CAPTURES: &str = "captures";
const PICKS: &str = "picks";
const MAX_AGE: Duration = Duration::from_secs(24 * 3600);

/// Removes originals older than a day, except the captures in `pending`: photos taken while Android
/// had closed the app and not yet given back to an observation, which stay however old they are
/// (D-036). A pending capture is matched by its file name, unique in `captures/`: Android names the
/// cache folder by more than one path. Returns the number removed; a file that cannot be removed is
/// logged and left for the next start. Symlinks and folders are not touched.
pub fn purge_originals(cache_dir: &Path, pending: &[PathBuf], now: SystemTime) -> usize {
    let mut removed = 0;
    for sub in [CAPTURES, PICKS] {
        let Ok(entries) = std::fs::read_dir(cache_dir.join(sub)) else { continue };
        for e in entries.flatten() {
            let waiting = sub == CAPTURES && pending.iter().any(|p| p.file_name() == Some(e.file_name().as_os_str()));
            let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue };
            let old = m.modified().ok().and_then(|t| now.duration_since(t).ok()).is_some_and(|age| age > MAX_AGE);
            if waiting || !old || !m.file_type().is_file() {
                continue;
            }
            match std::fs::remove_file(e.path()) {
                Ok(()) => removed += 1,
                Err(err) => log::warn!("could not remove {}: {err}", e.path().display()),
            }
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(p: &Path, hours: u64) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let f = std::fs::File::create(p).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(hours * 3600)).unwrap();
    }

    #[test]
    fn old_originals_go_and_a_capture_waiting_to_be_recovered_stays_however_old() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path();
        for (name, hours) in [("captures/old.jpg", 25), ("captures/waiting.jpg", 24 * 30), ("captures/young.jpg", 23), ("picks/old.img", 25), ("picks/young.jpg", 23), ("picks/waiting.jpg", 25), ("WebView/old", 100)] {
            file(&cache.join(name), hours);
        }
        // The plugin's own spelling of the cache folder, not the one the app uses.
        let pending = [PathBuf::from("/data/data/com.checkflat.app/cache/captures/waiting.jpg")];
        assert_eq!(purge_originals(cache, &pending, SystemTime::now()), 3);
        let left = |name: &str| cache.join(name).exists();
        assert!(!left("captures/old.jpg") && !left("picks/old.img"));
        assert!(!left("picks/waiting.jpg"), "only a capture can be waiting");
        assert!(left("captures/waiting.jpg"), "still waiting to be recovered");
        assert!(left("captures/young.jpg") && left("picks/young.jpg"), "younger than a day");
        assert!(left("WebView/old"), "nothing else in the cache is touched");

        // Once recovered it is an original like any other.
        assert_eq!(purge_originals(cache, &[], SystemTime::now()), 1);
        assert!(!left("captures/waiting.jpg"));
        assert_eq!(purge_originals(&cache.join("none"), &[], SystemTime::now()), 0, "no cache folder yet");
    }

    /// The other half of the startup cleaning: reports and exported projects share one folder.
    #[test]
    fn shared_copies_older_than_a_day_go_and_a_younger_export_stays() {
        let dir = tempfile::tempdir().unwrap();
        let share = dir.path().join("reports");
        let (old, young) = (share.join("p1/s1/Obra - 2026-12-27.zip"), share.join("p1/s2/Obra - 2026-12-28.zip"));
        let (old_pdf, old_part) = (share.join("p2/s1/Obra.pdf"), share.join("p3/s1/Obra.zip.part"));
        for (p, hours) in [(&old, 25), (&young, 23), (&old_pdf, 25), (&old_part, 25)] {
            file(p, hours);
        }
        crate::reports::purge_share_copies(&share, SystemTime::now());
        assert!(young.exists(), "an export of the last 24 h can still be saved or shared");
        assert!(!old.exists() && !old_pdf.exists() && !old_part.exists());
        assert!(!share.join("p2").exists(), "emptied folders go too");
    }
}
