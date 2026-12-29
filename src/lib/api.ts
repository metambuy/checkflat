// Typed wrappers over Tauri commands. Errors are { code, message, pages?, count? } (src-tauri/src/error.rs).
import { invoke } from "@tauri-apps/api/core";
import type { Annotation } from "./annotate/model";

export interface AppError {
  code: string;
  message: string;
  pages?: number;
  count?: number;
  /** The offending token of `template_unknown_token`. */
  detail?: string;
}
export interface ProjectSummary {
  id: string;
  name: string;
  address: string;
  planCount: number;
  createdAt: string;
  updatedAt: string;
}
export type Scope = "project" | "fraction";
export interface Project {
  id: string;
  name: string;
  address: string;
  /** Project code shown by {PROJ} in the ref template (may be empty). */
  code: string;
  /** Ref template, e.g. "{PROJ}-{FRAC}-{SEQ:2}". */
  refTemplate: string;
  /** Whether sequence numbers run per project or per fraction (D-020). */
  seqScope: Scope;
  nextSeq: number;
  /**
   * The scope can no longer change: a number is issued. After the first report this is for good;
   * before it, deleting every observation returns the counters to 1 and unlocks it (D-031).
   */
  scopeLocked: boolean;
  /** Some sequence is frozen (a report, or numbers from before Sprint 7b): a lock is then for good. */
  numbersFrozen: boolean;
  observationCount: number;
  createdAt: string;
  updatedAt: string;
}
export interface Fraction {
  id: string;
  projectId: string;
  code: string;
  nextSeq: number;
  createdAt: string;
}
export interface Plan {
  id: string;
  projectId: string;
  filePath: string;
  title: string;
  widthPt: number;
  heightPt: number;
  createdAt: string;
}
export interface PdfInfo {
  pageCount: number;
  widthPt: number;
  heightPt: number;
}
export interface StagedPlan {
  token: string;
  displayName: string | null;
  /** null when the source has no usable name; use t("plan.default_title") */
  defaultTitle: string | null;
  info: PdfInfo;
}

export interface Observation {
  id: string;
  projectId: string;
  planId: string;
  /** Fraction code (canonical spelling); "" when none. */
  fraction: string;
  seq: number;
  /** The sequence the number belongs to: "" (per project, or no fraction) or the fraction code. */
  seqKey: string;
  /** No generated report has included its sequence yet: deleting an earlier observation in it renumbers this one (D-031). */
  provisional: boolean;
  /** Full displayed ref, computed by the backend from the project's template (e.g. "LAM-A-03"). */
  ref: string;
  /** Short pin-marker label: "3" (numbers per project) or "A-03" (per fraction). */
  marker: string;
  xNorm: number;
  yNorm: number;
  description: string;
  createdVisitId: string | null;
  resolvedVisitId: string | null;
  /** Number and date (`yyyy-mm-dd`) of the visit `resolvedVisitId`. With `resolvedAt` null they say where a reopened observation had been closed (D-033). */
  resolvedVisitNumber: number | null;
  resolvedVisitDate: string | null;
  /** Closed or open is this alone: an observation a later visit reopened has no `resolvedAt` and keeps `resolvedVisitId`. */
  resolvedAt: string | null;
  createdAt: string;
  updatedAt: string;
}
/** What deleting an observation would do to the numbers (D-031). */
export interface DeleteEffect {
  /** Its ref as it is now. */
  ref: string;
  /** Its sequence is not frozen yet: the numbers after it move down by one. */
  provisional: boolean;
  /** Observations after it in its sequence, on every plan. */
  after: number;
  /** The first of them, by its ref as it is now; null when it is the last. */
  nextRef: string | null;
  /** That observation's ref after the delete (its own fraction, the new number); equal to `nextRef` when frozen. */
  nextNewRef: string | null;
  /** When it is the last of a provisional sequence: the number the next new observation in that sequence gets (not a ref: that depends on its fraction). */
  reissuedSeq: number | null;
}
/**
 * A row of the observation list: the observation, its plan's title and its first photo. `photoId` is
 * null for an observation without a photo; `thumbPath` is the photo's small list thumbnail if it has
 * been made — null while it has not (ask for it with `ensureThumbnails`); `thumbAnnotation` is drawn
 * over it by the page, never baked into the file.
 */
export interface ObservationRow extends Observation {
  planTitle: string;
  photoId: string | null;
  thumbPath: string | null;
  thumbAnnotation: Annotation | null;
}
/** A list thumbnail that exists (absolute path, for convertFileSrc). */
export interface ThumbReady {
  photoId: string;
  path: string;
}
/** A stored photo; `path` is absolute, for convertFileSrc (asset protocol, `$APPDATA/projects/**`). */
export interface Photo {
  id: string;
  observationId: string;
  path: string;
  /** UTC, RFC 3339. */
  takenAt: string;
  /** The shapes drawn on it (Sprint 4); null when nothing is drawn. */
  annotation: Annotation | null;
}
/** A processed photo (≤ 1600 px JPEG) waiting for the observation save; `path` is under `$APPDATA/tmp/**`. */
export interface StagedPhoto {
  token: string;
  path: string;
  takenAt: string;
  /** Drawn in the sheet before the save; null until then (the backend never sets it). */
  annotation: Annotation | null;
}
/** What the save takes for each new photo. */
export interface PhotoInput {
  token: string;
  takenAt: string;
  annotation: Annotation | null;
}
/** A stored photo's new annotation (edit mode); null clears it. */
export interface PhotoAnnotation {
  photoId: string;
  annotation: Annotation | null;
}
export interface TileLevel {
  /** Long side in px; the level's directory name. */
  size: number;
  width: number;
  height: number;
  cols: number;
  rows: number;
}
export interface TileManifest {
  version: number;
  tile: number;
  widthPt: number;
  heightPt: number;
  /** Finished levels, smallest first. */
  levels: TileLevel[];
}
export interface TileInfo {
  /** Absolute paths for convertFileSrc (asset protocol, scope $APPDATA/projects/**). */
  dir: string;
  pdf: string;
  manifest: TileManifest | null;
}

/** One of a project's reports (`reports/<project>-<stamp>.json`, D-028, D-030). */
export interface ReportInfo {
  v: number;
  /** The report's id (the stamp of its file name); what Open, Share, Save and Delete take. */
  id: string;
  /** The stored file's name (internal). */
  file: string;
  /** What other apps show: "<project> - <fractions> - yyyy-mm-dd - PT.pdf". */
  name: string;
  lang: "en" | "pt";
  /** The fractions it includes (`""` = observations without a fraction); null = all of them. */
  fractions: string[] | null;
  pages: number;
  bytes: number;
  /** The visit it was made in (null: made before visits existed, or in a project with none). */
  visit: { id: string; number: number; date: string } | null;
  /** UTC, RFC 3339: when it was generated. */
  createdAt: string;
  /** Made on another device and imported with the project (D-035): the PDF is there, so it can only be deleted here. */
  pdfElsewhere?: boolean;
}
/** What `generate_report` did. The timings are shown only in spike builds. */
export interface ReportResult {
  report: ReportInfo;
  stats: {
    observations: number;
    /** Closed observations printed with a plan crop (the closed section, D-033). */
    closed: number;
    photos: number;
    /** Photos whose file could not be read; left out of the report. */
    skippedPhotos: number;
    /** Observations, open or closed, without a plan snapshot (plan never prepared on this device). */
    withoutSnapshot: number;
    snapshotMs: number;
    photoMs: number;
  };
  compileMs: number;
  pdfMs: number;
  totalMs: number;
}
/** One line of the project screen's Fractions section (`""` = no fraction). */
export interface FractionCount {
  code: string;
  /** Open observations. */
  count: number;
  /** Closed (resolved) observations (D-032). */
  closed: number;
}
/** A visit to the site (D-032): numbered per project, at most one open at a time. */
export interface Visit {
  id: string;
  projectId: string;
  number: number;
  /** `yyyy-mm-dd`, the day of the visit (the device's local day when it started, editable). */
  date: string;
  attendees: string;
  /** UTC, RFC 3339; null while the visit is open. */
  closedAt: string | null;
  createdAt: string;
}
/** The project screen's visit card: the open visit (else the latest one) and its follow-up counts. */
export interface VisitStatus {
  visit: Visit | null;
  /** Still open and created in an earlier visit: what this visit follows up. */
  carriedOpen: number;
  /** Resolved in this visit. */
  resolvedHere: number;
  /** Created in this visit. */
  newHere: number;
  /** All the open observations of the project. */
  openTotal: number;
}
/** A report run in progress (`report_running`, D-029). */
export interface RunningReport {
  projectId: string;
  lang: "en" | "pt";
}
/** A finished export, in the share cache (gone after a day: `archive_gone`). */
export interface Exported {
  id: string;
  /** The file's name. */
  name: string;
  bytes: number;
  photos: number;
  /** Photos whose file was missing or unreadable: not in the file. */
  missingPhotos: number;
}
/** What a picked project file holds, checked whole (D-035). */
export interface ArchivePreview {
  token: string;
  projectId: string;
  name: string;
  /** UTC, RFC 3339. */
  exportedAt: string;
  counts: { plans: number; visits: number; observations: number; photos: number };
  missingPhotos: number;
  /** The same project on this device; `newerHere`: changed here after the file's version. */
  existing: { name: string; newerHere: boolean } | null;
}
export type ImportChoice = "new" | "replace" | "copy";
/** The installed version: Android's versionName + versionCode (the CI run number); on desktop the package version and the CI run number when the build had one (D-029). */
export interface AppVersion {
  version: string;
  build: string | null;
}

export function isAppError(e: unknown): e is AppError {
  return typeof e === "object" && e !== null && "code" in e && "message" in e;
}
export function asAppError(e: unknown): AppError {
  return isAppError(e) ? e : { code: "internal", message: String(e) };
}

/** The counts of a report and the memory they are estimated to need; `over` = past the phone's limit (D-034). */
export interface ReportEstimate {
  open: number;
  photos: number;
  closed: number;
  mb: number;
  over: boolean;
}

export const api = {
  listProjects: () => invoke<ProjectSummary[]>("list_projects"),
  getProject: (id: string) => invoke<Project>("get_project", { id }),
  createProject: (name: string, address: string) => invoke<Project>("create_project", { name, address }),
  renameProject: (id: string, name: string) => invoke<Project>("rename_project", { id, name }),
  updateProjectAddress: (id: string, address: string) => invoke<Project>("update_project_address", { id, address }),
  deleteProject: (id: string) => invoke<void>("delete_project", { id }),
  updateRefSettings: (id: string, code: string, template: string, scope: Scope) =>
    invoke<Project>("update_ref_settings", { id, code, template, scope }),
  /** Next ref under unsaved settings (errors: code_*, template_*). */
  previewRefSettings: (id: string, code: string, template: string, scope: Scope, fraction: string) =>
    invoke<string>("preview_ref_settings", { id, code, template, scope, fraction }),
  listFractions: (projectId: string) => invoke<Fraction[]>("list_fractions", { projectId }),
  addFraction: (projectId: string, code: string) => invoke<Fraction>("add_fraction", { projectId, code }),
  deleteFraction: (id: string) => invoke<void>("delete_fraction", { id }),
  listPlans: (projectId: string) => invoke<Plan[]>("list_plans", { projectId }),
  stagePlanSource: (source: string) => invoke<StagedPlan>("stage_plan_source", { source }),
  importPlan: (projectId: string, token: string, title: string) => invoke<Plan>("import_plan", { projectId, token, title }),
  discardStagedPlan: (token: string) => invoke<void>("discard_staged_plan", { token }),
  renamePlan: (id: string, title: string) => invoke<Plan>("rename_plan", { id, title }),
  deletePlan: (id: string) => invoke<void>("delete_plan", { id }),
  getPlan: (id: string) => invoke<Plan>("get_plan", { id }),
  listPins: (planId: string) => invoke<Observation[]>("list_pins", { planId }),
  /** The project's observations, open and closed, newest first; the list screen filters them. */
  listObservations: (projectId: string) => invoke<ObservationRow[]>("list_observations", { projectId }),
  /** Makes the missing list thumbnails among these photos and returns those that are ready (a broken photo is left out). */
  ensureThumbnails: (projectId: string, photoIds: string[]) => invoke<ThumbReady[]>("ensure_thumbnails", { projectId, photoIds }),
  /** Save of the observation sheet: adds the fraction if new and takes the next number. */
  /** One to three photos are required (`photo_required` / `photo_limit`, D-025). */
  createObservation: (planId: string, x: number, y: number, fraction: string, description: string, photos: PhotoInput[]) =>
    invoke<Observation>("create_observation", { planId, x, y, fraction, description, photos }),
  /** Edit mode: description, photos and the kept photos' annotations (fraction and ref are fixed). One to three photos must remain. */
  updateObservation: (id: string, description: string, photos: PhotoInput[], removePhotoIds: string[], annotations: PhotoAnnotation[]) =>
    invoke<Observation>("update_observation", { id, description, photos, removePhotoIds, annotations }),
  /** `source`: absolute path (Android plugin cache copy, Windows picker) or content:// URI. `timeZone` / `utcOffsetMin`: the device's, as in `generateReport`, for photos that state no zone. */
  stagePhoto: (source: string, timeZone: string, utcOffsetMin: number) =>
    invoke<Omit<StagedPhoto, "annotation">>("stage_photo", { source, timeZone, utcOffsetMin }).then((p): StagedPhoto => ({ ...p, annotation: null })),
  discardStagedPhoto: (token: string) => invoke<void>("discard_staged_photo", { token }),
  /** The subset of `tokens` whose staged file still exists. */
  existingStagedPhotos: (tokens: string[]) => invoke<string[]>("existing_staged_photos", { tokens }),
  /** Per-device settings (not part of project data). */
  getSetting: (key: string) => invoke<string | null>("get_setting", { key }),
  setSetting: (key: string, value: string) => invoke<void>("set_setting", { key, value }),
  listPhotos: (observationId: string) => invoke<Photo[]>("list_photos", { observationId }),
  /** The ref the next observation in `fraction` would get (stored settings). */
  previewRef: (projectId: string, fraction: string) => invoke<string>("preview_ref", { projectId, fraction }),
  movePin: (id: string, x: number, y: number) => invoke<Observation>("move_pin", { id, x, y }),
  /** Deletes a pin; in a provisional sequence the later numbers move down (re-read the pins). */
  deletePin: (id: string) => invoke<void>("delete_pin", { id }),
  /** What deleting a pin would do to the numbers, for the confirmation (D-031). */
  pinDeleteEffect: (id: string) => invoke<DeleteEffect>("pin_delete_effect", { id }),
  planTilesInfo: (planId: string) => invoke<TileInfo>("plan_tiles_info", { planId }),
  /** `data` is base64 WebP (Android IPC would send a Uint8Array as a JSON number array). */
  writePlanTile: (planId: string, size: number, x: number, y: number, data: string) =>
    invoke<void>("write_plan_tile", { planId, size, x, y, data }),
  writePlanTileManifest: (planId: string, manifest: TileManifest) => invoke<void>("write_plan_tile_manifest", { planId, manifest }),
  clearPlanTiles: (planId: string) => invoke<void>("clear_plan_tiles", { planId }),
  /** Writes the project's report PDF (one run at a time: `report_busy`). `timeZone`: IANA name of the device's zone; `utcOffsetMin`: its current offset (fallback). */
  generateReport: (projectId: string, lang: "en" | "pt", timeZone: string, utcOffsetMin: number, fractions: string[] | null) =>
    invoke<ReportResult>("generate_report", { projectId, lang, timeZone, utcOffsetMin, fractions }),
  /** What the report of these fractions would need; freezes no number (D-034). */
  reportEstimate: (projectId: string, fractions: string[] | null) => invoke<ReportEstimate>("report_estimate", { projectId, fractions }),
  /** The project's reports, newest first (D-030). */
  listReports: (projectId: string) => invoke<ReportInfo[]>("list_reports", { projectId }),
  /** Deletes a report: its PDF, metadata and share copies. */
  deleteReport: (projectId: string, reportId: string) => invoke<void>("delete_report", { projectId, reportId }),
  /** Open and closed observations per fraction, "no fraction" (`""`) first when it has any (D-030, D-032). */
  fractionSummary: (projectId: string) => invoke<FractionCount[]>("fraction_summary", { projectId }),
  /** The visit card: the open visit (else the latest) with the follow-up counts (D-032). */
  getVisitStatus: (projectId: string) => invoke<VisitStatus>("get_visit_status", { projectId }),
  /** `date`: `yyyy-mm-dd`. Refused (`visit_open`) while another visit is open, unless `replacing`
   * names it: that visit is ended in the same transaction (the gate's "end it and start new"). */
  startVisit: (projectId: string, date: string, attendees: string, replacing?: string) => invoke<Visit>("start_visit", { projectId, date, attendees, replacing: replacing ?? null }),
  updateVisit: (id: string, date: string, attendees: string) => invoke<Visit>("update_visit", { id, date, attendees }),
  /** Ends the visit; what is still open carries over to the next one. */
  closeVisit: (id: string) => invoke<Visit>("close_visit", { id }),
  /** Cancels an open visit nothing was done in (`visit_in_use` otherwise). */
  discardVisit: (id: string) => invoke<void>("discard_visit", { id }),
  /** Marks it resolved in the open visit (`no_open_visit` without one). */
  resolveObservation: (id: string) => invoke<Observation>("resolve_observation", { id }),
  /** Opens it again with the same number, in the open visit (`no_open_visit` without one), whichever visit resolved it (D-033). */
  reopenObservation: (id: string) => invoke<Observation>("reopen_observation", { id }),
  /** The report run in progress, if any: a page reloaded during a run still sees it (D-029). */
  reportRunning: () => invoke<RunningReport | null>("report_running"),
  /** Opens a report in a PDF viewer (Android) or the default PDF app (desktop) (`no_pdf_app`, `no_report`). */
  openReport: (projectId: string, reportId: string) => invoke<void>("open_report", { projectId, reportId }),
  /** Android: shares a report through the share sheet (`no_share_app`, `no_report`). */
  shareReport: (projectId: string, reportId: string, title: string) => invoke<void>("share_report", { projectId, reportId, title }),
  /** Desktop: "Save a copy…" — a save dialog, then a copy of the report; the saved file's name, or null when cancelled (`save_failed`, `no_report`). */
  saveReportCopy: (projectId: string, reportId: string, title: string) => invoke<string | null>("save_report_copy", { projectId, reportId, title }),
  /** Android: writes the project's file and fixes its numbers. `date`: the device's local day, for the name. */
  exportProject: (projectId: string, date: string) => invoke<Exported>("export_project", { projectId, date }),
  /** Android: the system's save dialog; false when cancelled (`save_failed`, `no_space`, `archive_gone`). */
  saveExport: (projectId: string, exportId: string) => invoke<boolean>("save_export", { projectId, exportId }),
  shareExport: (projectId: string, exportId: string, title: string) => invoke<void>("share_export", { projectId, exportId, title }),
  /** Desktop: the file picker, then the whole file checked (`archive_*`); null when cancelled. */
  pickProjectArchive: (title: string) => invoke<ArchivePreview | null>("pick_project_archive", { title }),
  /** Desktop: `name` is the copy's; returns the project's id (`report_busy` for a replace during a report). */
  importProject: (token: string, choice: ImportChoice, name: string | null) => invoke<string>("import_project", { token, choice, name }),
  discardProjectArchive: (token: string) => invoke<void>("discard_project_archive", { token }),
  appVersion: () => invoke<AppVersion>("app_version"),
  /** Android: sends the app to the background as Home does (Back on the Projects screen during a report run, D-029). */
  appToBackground: () => invoke<void>("app_to_background"),
  /** Debug builds only (the command does not exist in release builds, except local `dev-seed` ones): seeds `count` observations on a plan, with shapes on every photo when `annotate`. */
  devSeedObservations: (planId: string, count: number, annotate: boolean, closed = false) => invoke<number>("dev_seed_observations", { planId, count, annotate, closed }),
};

/** The device's IANA time zone (e.g. "Europe/Lisbon"); "" when the WebView cannot say. */
export function deviceTimeZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone ?? "";
  } catch {
    return "";
  }
}
/** Current offset in minutes east of UTC (same convention as `stage_photo`). */
export const utcOffsetMin = () => -new Date().getTimezoneOffset();

export const ptToMm = (pt: number) => Math.round((pt / 72) * 25.4);
