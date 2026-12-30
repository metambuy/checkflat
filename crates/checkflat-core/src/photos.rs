//! Photo import (D-022). `stage` takes the picked or captured image once, applies its EXIF
//! orientation, downsizes it to at most [`MAX_LONG_SIDE`] px on the long side and writes a JPEG to
//! `tmp/<token>.jpg` together with the capture time; the observation save then moves it into
//! `projects/<project_id>/photos/<photo_id>.jpg` (`repo::photos::attach`). The stored JPEG carries
//! no EXIF: the orientation is already applied (a viewer must not rotate it again) and GPS is gone.
//!
//! Decoders: JPEG, PNG and WebP. HEIC/HEIF is not readable here; on Android the plugin converts it
//! to JPEG before the file reaches this module.
use std::io::{Cursor, Read, Write};
use std::path::Path;

use exif::{In, Tag, Value};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageFormat, ImageReader};
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use time::macros::format_description;
use time::{OffsetDateTime, PrimitiveDateTime, UtcOffset};

use crate::annotation::Annotation;
use crate::paths::{photo_file, photo_thumb_file, staging_photo, TMP_DIR};
use crate::{clock, ids, CoreError, Result};

pub const MAX_LONG_SIDE: u32 = 1600;
pub const JPEG_QUALITY: u8 = 85;
/// Long side of a list thumbnail. The list shows it in a 56 CSS px square; 224 px keeps the short
/// side of a 4:3 photo at 168 px, i.e. sharp at three device pixels per CSS pixel (the client's phone),
/// and 56 of them decode to under 10 MB where the 1600 px originals took ≈ 7.7 MB each (D-027).
pub const THUMB_LONG_SIDE: u32 = 224;
pub const THUMB_QUALITY: u8 = 80;
/// Larger sources are refused before decoding (a 50 MP phone JPEG is ~15 MB).
pub const MAX_SOURCE_BYTES: u64 = 50 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StagedPhoto {
    pub token: String,
    /// UTC, RFC 3339: EXIF capture time, or now when the file has none.
    pub taken_at: String,
}

/// A staged photo handed back by the UI when the observation is saved, with the shapes drawn on it
/// before the save (validated and stored by `repo::photos::attach`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoInput {
    pub token: String,
    pub taken_at: String,
    #[serde(default)]
    pub annotation: Option<Annotation>,
}

/// A stored photo's new annotation, handed back by the edit sheet's save (`None` clears it).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoAnnotation {
    pub photo_id: String,
    #[serde(default)]
    pub annotation: Option<Annotation>,
}

#[derive(Debug)]
pub struct Processed {
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub taken_at: Option<String>,
}

fn unreadable(e: impl std::fmt::Display) -> CoreError {
    CoreError::UnreadableImage(e.to_string())
}

/// `ftyp` box with a HEIC/HEIF major brand.
fn is_heif(bytes: &[u8]) -> bool {
    bytes.len() >= 12
        && &bytes[4..8] == b"ftyp"
        && matches!(&bytes[8..12], b"heic" | b"heix" | b"hevc" | b"hevx" | b"hevm" | b"hevs" | b"heim" | b"heis" | b"mif1" | b"mif2" | b"msf1")
}

/// Whether a JPEG reaches its end marker. The decoder fills whatever is missing from a cut file with grey
/// and reports nothing, so a photo the camera is still writing would be stored like that (D-036). Walks
/// the segments: the thumbnail inside the EXIF has an end marker of its own, and phones append data
/// after the real one.
fn jpeg_is_complete(b: &[u8]) -> bool {
    let mut i = 2; // after SOI
    while i + 1 < b.len() {
        if b[i] != 0xFF {
            i += 1; // compressed data, or stray bytes between segments
            continue;
        }
        match b[i + 1] {
            0xD9 => return true,
            0xFF => i += 1,                            // fill byte
            0x00 | 0x01 | 0xD0..=0xD8 => i += 2, // an escaped FF in the data, or a marker without content
            _ => {
                let Some(len) = b.get(i + 2..i + 4) else { return false };
                i += 2 + usize::from(u16::from_be_bytes([len[0], len[1]])).max(2);
            }
        }
    }
    false
}

/// Decode, apply EXIF orientation, downsize, re-encode. A JPEG that is cut short is refused. `zone` is the device's, assumed for an EXIF
/// time that states none ([`exif_taken_at`]).
pub fn process(bytes: &[u8], zone: &TimeZone) -> Result<Processed> {
    if is_heif(bytes) {
        return Err(CoreError::UnsupportedImage);
    }
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(unreadable)?;
    if reader.format() == Some(ImageFormat::Jpeg) && !jpeg_is_complete(bytes) {
        return Err(unreadable("the JPEG is incomplete"));
    }
    let mut decoder = reader.into_decoder().map_err(unreadable)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let taken_at = decoder.exif_metadata().ok().flatten().and_then(|c| exif_taken_at(&c, zone));
    let mut img = DynamicImage::from_decoder(decoder).map_err(unreadable)?;
    img.apply_orientation(orientation);
    if img.width().max(img.height()) > MAX_LONG_SIDE {
        // Triangle: close to Lanczos for photos at a fraction of the cost on a phone CPU.
        img = img.resize(MAX_LONG_SIDE, MAX_LONG_SIDE, FilterType::Triangle);
    }
    let rgb = img.to_rgb8(); // JPEG has no alpha
    let (width, height) = (rgb.width(), rgb.height());
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY)
        .write_image(rgb.as_raw(), width, height, ExtendedColorType::Rgb8)
        .map_err(unreadable)?;
    Ok(Processed { jpeg, width, height, taken_at })
}

/// Read `source` (at most [`MAX_SOURCE_BYTES`]), process it and write `tmp/<token>.jpg`
/// (temp file + fsync + rename). Nothing is left behind on error.
pub fn stage(data_dir: &Path, source: impl Read, zone: &TimeZone) -> Result<StagedPhoto> {
    let mut bytes = Vec::new();
    source.take(MAX_SOURCE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_SOURCE_BYTES {
        return Err(unreadable("file is larger than 50 MB"));
    }
    let processed = process(&bytes, zone)?;
    drop(bytes);

    std::fs::create_dir_all(data_dir.join(TMP_DIR))?;
    let token = ids::new_id();
    let dest = staging_photo(&token).resolve(data_dir);
    let part = dest.with_extension("jpg.part");
    let written = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&part)?;
        f.write_all(&processed.jpeg)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&part, &dest)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&part);
        return Err(e.into());
    }
    Ok(StagedPhoto { token, taken_at: processed.taken_at.unwrap_or_else(clock::now_iso) })
}

/// Absolute location of a staged photo (for the asset protocol).
pub fn staged_path(data_dir: &Path, token: &str) -> Result<std::path::PathBuf> {
    if !ids::is_id(token) {
        return Err(CoreError::Validation("invalid token".into()));
    }
    Ok(staging_photo(token).resolve(data_dir))
}

/// Which of these tokens still have their staged file (the 24 h `tmp/` rule may have removed some).
/// Anything that is not a token is reported as missing.
pub fn staged_present(data_dir: &Path, tokens: &[String]) -> Vec<String> {
    tokens
        .iter()
        .filter(|t| staged_path(data_dir, t).map(|p| p.is_file()).unwrap_or(false))
        .cloned()
        .collect()
}

/// Discard a staged photo (removed from the sheet, or the sheet was cancelled). A missing file is fine.
pub fn discard_staged(data_dir: &Path, token: &str) -> Result<()> {
    match std::fs::remove_file(staged_path(data_dir, token)?) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// UTC ISO capture time from a raw EXIF chunk (TIFF structure, optionally with the `Exif\0\0`
/// prefix). `DateTimeOriginal`, else `DateTimeDigitized`, else `DateTime`; the zone is
/// `OffsetTimeOriginal`/`OffsetTime` when present.
///
/// **A time without a zone** is read as the device's local time on that date (D-036): with the offset
/// `zone` had then, not the one it has today, so a photo from the other side of a clock change is not
/// an hour off. The report prints it with the same rules, so it shows the time the camera wrote.
pub fn exif_taken_at(chunk: &[u8], zone: &TimeZone) -> Option<String> {
    let raw = chunk.strip_prefix(b"Exif\0\0").unwrap_or(chunk).to_vec();
    let exif = exif::Reader::new().read_raw(raw).ok()?;
    let ascii = |tag: Tag| -> Option<String> {
        match &exif.get_field(tag, In::PRIMARY)?.value {
            Value::Ascii(v) => {
                let s = std::str::from_utf8(v.first()?).ok()?;
                let s = s.trim_matches(|c: char| c == '\0' || c.is_whitespace());
                (!s.is_empty()).then(|| s.to_string())
            }
            _ => None,
        }
    };
    let local = ascii(Tag::DateTimeOriginal).or_else(|| ascii(Tag::DateTimeDigitized)).or_else(|| ascii(Tag::DateTime))?;
    let offset = ascii(Tag::OffsetTimeOriginal).or_else(|| ascii(Tag::OffsetTime)).and_then(|s| parse_offset_secs(&s));
    exif_local_to_iso(&local, offset, zone)
}

/// `+02:00` / `-03:30` → seconds east of UTC.
fn parse_offset_secs(s: &str) -> Option<i32> {
    let sign = match s.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let (h, m) = s[1..].split_once(':')?;
    let (h, m): (i32, i32) = (h.parse().ok()?, m.parse().ok()?);
    (h <= 14 && m < 60).then_some(sign * (h * 3600 + m * 60))
}

/// EXIF local time `2026:10:05 14:03:09` → UTC ISO string: at `offset_secs` east of UTC when the file
/// states it, else by the rules of `zone` on that date. In the hour that repeats when the clocks go back
/// the first of the two is taken; a time in the hour skipped in spring moves on by that hour. Zero or
/// pre-2000 dates (cameras without a clock write `0000:00:00 …`) are rejected.
pub fn exif_local_to_iso(local: &str, offset_secs: Option<i32>, zone: &TimeZone) -> Option<String> {
    let t = PrimitiveDateTime::parse(local, format_description!("[year]:[month]:[day] [hour]:[minute]:[second]")).ok()?;
    if t.year() < 2000 {
        return None;
    }
    if let Some(secs) = offset_secs {
        return Some(clock::format_iso(t.assume_offset(UtcOffset::from_whole_seconds(secs).ok()?)));
    }
    let local = DateTime::new(t.year() as i16, u8::from(t.month()) as i8, t.day() as i8, t.hour() as i8, t.minute() as i8, t.second() as i8, 0).ok()?;
    let at = zone.to_ambiguous_timestamp(local).compatible().ok()?;
    Some(clock::format_iso(OffsetDateTime::from_unix_timestamp(at.as_second()).ok()?))
}

/// A small JPEG of a stored photo: long side at most [`THUMB_LONG_SIDE`] (never enlarged), the
/// aspect ratio kept — the shapes drawn on the photo are fractions of its size, so the same overlay
/// fits the thumbnail — and no shapes baked in. The stored file is already upright and without EXIF.
pub fn make_thumb(photo_jpeg: &[u8]) -> Result<Vec<u8>> {
    let mut img = ImageReader::new(Cursor::new(photo_jpeg)).with_guessed_format().map_err(unreadable)?.decode().map_err(unreadable)?;
    if img.width().max(img.height()) > THUMB_LONG_SIDE {
        img = img.thumbnail(THUMB_LONG_SIDE, THUMB_LONG_SIDE);
    }
    let rgb = img.to_rgb8();
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, THUMB_QUALITY)
        .write_image(rgb.as_raw(), rgb.width(), rgb.height(), ExtendedColorType::Rgb8)
        .map_err(unreadable)?;
    Ok(jpeg)
}

/// Write `bytes` to `dest` so that `dest` is never seen half written: a uniquely named temporary
/// file in the same directory, fsync, then rename (atomic on one filesystem). A kill in the middle
/// leaves only the `….tmp`, which names no photo and is quarantined by the next startup sweep; two
/// writers of the same `dest` cannot interleave (each has its own temporary file, the last rename
/// wins with a complete file). Nothing is left behind on an error.
pub fn write_atomic(dest: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let part = dest.with_file_name(format!("{name}.{}.tmp", ids::new_id()));
    let written = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&part)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&part, dest)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

/// The list thumbnail of a stored photo, if it has been made.
pub fn thumb_path(data_dir: &Path, project_id: &str, photo_id: &str) -> Option<std::path::PathBuf> {
    let p = photo_thumb_file(project_id, photo_id).resolve(data_dir);
    p.is_file().then_some(p)
}

/// Make sure the photo has its list thumbnail (`<photo_id>.thumb.jpg`) and return its path. Reads
/// the stored file, writes the thumbnail atomically ([`write_atomic`]); a thumbnail that exists is
/// returned as it is. Needs no database (so it runs outside the connection's lock); a photo file
/// that is gone is `NotFound`. Ids that are not UUIDs are refused before any path is built.
pub fn ensure_thumb(data_dir: &Path, project_id: &str, photo_id: &str) -> Result<std::path::PathBuf> {
    if !ids::is_id(project_id) || !ids::is_id(photo_id) {
        return Err(CoreError::Validation("invalid photo id".into()));
    }
    if let Some(existing) = thumb_path(data_dir, project_id, photo_id) {
        return Ok(existing);
    }
    let bytes = match std::fs::read(photo_file(project_id, photo_id).resolve(data_dir)) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(CoreError::NotFound),
        Err(e) => return Err(e.into()),
    };
    let jpeg = make_thumb(&bytes)?;
    drop(bytes);
    let dest = photo_thumb_file(project_id, photo_id).resolve(data_dir);
    write_atomic(&dest, &jpeg)?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exif_time_to_utc() {
        let utc = clock::fixed_zone(0);
        assert_eq!(exif_local_to_iso("2026:10:05 14:03:09", Some(2 * 3600), &utc).as_deref(), Some("2026-10-05T12:03:09.000Z"));
        assert_eq!(exif_local_to_iso("2026:10:05 01:00:00", Some(-3 * 3600), &utc).as_deref(), Some("2026-10-05T04:00:00.000Z"));
        assert_eq!(exif_local_to_iso("0000:00:00 00:00:00", None, &utc), None);
        assert_eq!(exif_local_to_iso("garbage", None, &utc), None);
    }

    /// D-036: a time without a zone takes the offset the device's zone had on that date, whatever the
    /// date of the import. Portugal: UTC+1 until 2026-10-25 01:00 UTC, UTC+0 until 2027-03-28.
    #[test]
    fn a_time_without_a_zone_uses_the_devices_rules_on_that_date() {
        let lisbon = clock::device_zone("Europe/Lisbon", 0); // imported in winter
        let at = |local: &str| exif_local_to_iso(local, None, &lisbon).unwrap();
        assert_eq!(at("2026:10:20 11:00:00"), "2026-10-20T10:00:00.000Z", "summer time, one hour off before");
        assert_eq!(at("2026:10:30 10:00:00"), "2026-10-30T10:00:00.000Z");
        assert_eq!(at("2026:10:25 01:30:00"), "2026-10-25T00:30:00.000Z", "the repeated hour: the first one");
        assert_eq!(at("2027:03:28 01:30:00"), "2027-03-28T01:30:00.000Z", "the skipped hour: 02:30 summer time");
        // A zone in the file wins; an unknown zone name leaves the device's current offset.
        assert_eq!(exif_local_to_iso("2026:10:20 11:00:00", Some(0), &lisbon).unwrap(), "2026-10-20T11:00:00.000Z");
        let unknown = clock::device_zone("Mars/Olympus_Mons", 60);
        assert_eq!(exif_local_to_iso("2026:10:30 10:00:00", None, &unknown).unwrap(), "2026-10-30T09:00:00.000Z");
    }

    #[test]
    fn offsets() {
        assert_eq!(parse_offset_secs("+02:00"), Some(7200));
        assert_eq!(parse_offset_secs("-03:30"), Some(-12600));
        assert_eq!(parse_offset_secs("Z"), None);
        assert_eq!(parse_offset_secs("+25:00"), None);
    }

    #[test]
    fn heif_brands_are_recognised() {
        // Every HEIF/HEIC major brand (keep in step with HEIF_BRANDS in CameraCapturePlugin.kt).
        for brand in [b"heic", b"heix", b"hevc", b"hevx", b"hevm", b"hevs", b"heim", b"heis", b"mif1", b"mif2", b"msf1"] {
            let mut b = vec![0, 0, 0, 24];
            b.extend_from_slice(b"ftyp");
            b.extend_from_slice(brand);
            b.extend_from_slice(&[0; 8]);
            assert!(is_heif(&b), "{}", String::from_utf8_lossy(brand));
        }
        assert!(!is_heif(b"\xff\xd8\xff\xe0\x00\x10JFIF\0\x01\x01\x00"));
        let mut mp4 = vec![0, 0, 0, 24];
        mp4.extend_from_slice(b"ftypisom");
        mp4.extend_from_slice(&[0; 8]);
        assert!(!is_heif(&mp4), "a plain MP4 is not an image");
    }
}
