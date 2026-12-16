//! Pins (observations placed on a plan). `create_observation` is the save of the observation
//! sheet; the ref is computed in the core and returned as `ref` / `marker`.
use std::collections::HashMap;

use checkflat_core::annotation::{self, Annotation};
use checkflat_core::models::Observation;
use checkflat_core::photos::{self, PhotoAnnotation, PhotoInput};
use checkflat_core::repo::{observations, photos as photo_repo, plans, projects, visits};
use serde::Serialize;
use tauri::AppHandle;

use crate::error::AppResult;
use crate::state::run_db;

/// One row of the observation list: the observation, its plan's title, the numbers of the visits
/// that created and resolved it, and its first photo.
/// `photo_id` is that photo (`None` for an observation migrated from Sprint 3a that has none);
/// `thumb_path` is its small list thumbnail (absolute, for `convertFileSrc`) **if it has been made**
/// — otherwise `None` and the page asks for it with `ensure_thumbnails`, so the list never waits
/// for image work — and `thumb_annotation` the shapes to draw over it (never baked into the file).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObservationRow {
    #[serde(flatten)]
    pub observation: Observation,
    pub plan_title: String,
    pub created_visit_number: Option<i64>,
    pub resolved_visit_number: Option<i64>,
    pub photo_id: Option<String>,
    pub thumb_path: Option<String>,
    pub thumb_annotation: Option<Annotation>,
}

/// The project's observations, open and closed, newest first, for the list screen, which filters
/// them (the report orders them by reference instead, D-030).
#[tauri::command]
pub async fn list_observations(app: AppHandle, project_id: String) -> AppResult<Vec<ObservationRow>> {
    run_db(app, move |c, dir| {
        let titles: HashMap<String, String> = plans::list_for_project(c, &project_id)?.into_iter().map(|p| (p.id, p.title)).collect();
        let numbers: HashMap<String, i64> = visits::list(c, &project_id)?.into_iter().map(|v| (v.id, v.number)).collect();
        let number_of = |id: &Option<String>| id.as_ref().and_then(|id| numbers.get(id)).copied();
        let mut first = photo_repo::first_for_project(c, &project_id)?;
        Ok(observations::list_for_project(c, &project_id)?
            .into_iter()
            .map(|o| {
                let photo = first.remove(&o.id);
                ObservationRow {
                    plan_title: titles.get(&o.plan_id).cloned().unwrap_or_default(),
                    created_visit_number: number_of(&o.created_visit_id),
                    resolved_visit_number: number_of(&o.resolved_visit_id),
                    photo_id: photo.as_ref().map(|p| p.id.clone()),
                    thumb_path: photo
                        .as_ref()
                        .and_then(|p| photos::thumb_path(dir, &o.project_id, &p.id))
                        .map(|t| t.to_string_lossy().into_owned()),
                    thumb_annotation: photo.and_then(|p| annotation::parse_stored(p.annotation_json.as_deref())),
                    observation: o,
                }
            })
            .collect())
    })
    .await
}

/// The pins of a plan, open and resolved (the plan draws the resolved ones in green).
#[tauri::command]
pub async fn list_pins(app: AppHandle, plan_id: String) -> AppResult<Vec<Observation>> {
    run_db(app, move |c, _| observations::list_for_plan(c, &plan_id)).await
}

#[tauri::command]
pub async fn create_observation(
    app: AppHandle,
    plan_id: String,
    x: f64,
    y: f64,
    fraction: String,
    description: String,
    photos: Vec<PhotoInput>,
) -> AppResult<Observation> {
    run_db(app, move |c, dir| observations::create_observation(c, dir, &plan_id, x, y, &fraction, &description, &photos)).await
}

/// Edit mode of the sheet: description, photos and the kept photos' annotations (fraction and ref
/// are fixed).
#[tauri::command]
pub async fn update_observation(
    app: AppHandle,
    id: String,
    description: String,
    photos: Vec<PhotoInput>,
    remove_photo_ids: Vec<String>,
    annotations: Vec<PhotoAnnotation>,
) -> AppResult<Observation> {
    run_db(app, move |c, dir| observations::update_observation(c, dir, &id, &description, &photos, &remove_photo_ids, &annotations)).await
}

/// The ref the next observation in `fraction` would get with the project's stored settings.
#[tauri::command]
pub async fn preview_ref(app: AppHandle, project_id: String, fraction: String) -> AppResult<String> {
    run_db(app, move |c, _| {
        let p = projects::get(c, &project_id)?;
        projects::preview_ref(c, &project_id, &p.code, &p.ref_template, p.seq_scope, &fraction)
    })
    .await
}

#[tauri::command]
pub async fn move_pin(app: AppHandle, id: String, x: f64, y: f64) -> AppResult<Observation> {
    run_db(app, move |c, _| observations::move_pin(c, &id, x, y)).await
}

/// Deletes a pin; while its sequence is not frozen, the rest of the sequence is renumbered with
/// no gaps (D-031). The page re-reads its pins afterwards: their labels may have changed.
#[tauri::command]
pub async fn delete_pin(app: AppHandle, id: String) -> AppResult<()> {
    run_db(app, move |c, dir| observations::delete_pin(c, dir, &id)).await
}

/// What deleting this pin would do to the numbers, for the confirmation (D-031).
#[tauri::command]
pub async fn pin_delete_effect(app: AppHandle, id: String) -> AppResult<observations::DeleteEffect> {
    run_db(app, move |c, _| observations::delete_effect(c, &id)).await
}

/// Marks the observation resolved in the open visit (`no_open_visit` without one).
#[tauri::command]
pub async fn resolve_observation(app: AppHandle, id: String) -> AppResult<Observation> {
    run_db(app, move |c, _| observations::resolve(c, &id)).await
}

/// Opens it again, only in the visit that resolved it (`reopen_other_visit` otherwise).
#[tauri::command]
pub async fn reopen_observation(app: AppHandle, id: String) -> AppResult<Observation> {
    run_db(app, move |c, _| observations::reopen(c, &id)).await
}
