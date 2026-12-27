use std::sync::Arc;

use axum::{
    Form, Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::Redirect,
};
use serde::Deserialize;

use crate::{
    command::Builder,
    db::{Database, DateRange, Lift, Progress},
    poll::Poll,
    state::AppState,
    transcribe::Transcribe,
};

use super::{HttpError, exercise_redirect, with_db};

#[derive(Deserialize)]
pub(crate) struct LiftsQuery {
    date: String,
    #[serde(default)]
    from_offset: i16,
    #[serde(default)]
    to_offset: i16,
}

pub(crate) async fn list(
    State(state): State<Arc<AppState<impl Database, impl Poll, impl Transcribe, impl Builder>>>,
    Query(query): Query<LiftsQuery>,
) -> Result<Json<Vec<Lift>>, HttpError> {
    let range = DateRange {
        from: Some(query.date.clone()),
        to: Some(query.date),
        from_offset: query.from_offset,
        to_offset: query.to_offset,
    };
    with_db(state.database.clone(), move |db| db.lifts_by_date(range))
        .await
        .map(Json)
}

#[derive(Deserialize)]
pub(crate) struct ProgressQuery {
    exercise_id: Option<i64>,
    from: Option<String>,
    to: Option<String>,
    #[serde(default)]
    from_offset: i16,
    #[serde(default)]
    to_offset: i16,
    measurement_id: Option<i64>,
}

pub(crate) async fn progress(
    State(state): State<Arc<AppState<impl Database, impl Poll, impl Transcribe, impl Builder>>>,
    Query(query): Query<ProgressQuery>,
) -> Result<Json<Progress>, HttpError> {
    let range = DateRange {
        from: query.from,
        to: query.to,
        from_offset: query.from_offset,
        to_offset: query.to_offset,
    };
    with_db(state.database.clone(), move |db| {
        db.progress(query.exercise_id, range, query.measurement_id)
    })
    .await
    .map(Json)
}

#[derive(Deserialize)]
pub(crate) struct LiftEdit {
    exercise_id: i64,
}

pub(crate) async fn update(
    State(state): State<Arc<AppState<impl Database, impl Poll, impl Transcribe, impl Builder>>>,
    Path(id): Path<i64>,
    Form(edit): Form<LiftEdit>,
) -> Result<Redirect, HttpError> {
    let exercise_id = edit.exercise_id;
    let updated = with_db(state.database.clone(), move |db| {
        db.update_lift_exercise(id, exercise_id)
    })
    .await?;
    if !updated {
        return Err((StatusCode::NOT_FOUND, "Measurement not found."));
    }
    Ok(measurement_redirect(id, exercise_id))
}

pub(crate) async fn delete(
    State(state): State<Arc<AppState<impl Database, impl Poll, impl Transcribe, impl Builder>>>,
    Path(id): Path<i64>,
) -> Result<Redirect, HttpError> {
    let exercise = with_db(state.database.clone(), move |db| db.delete_lift(id)).await?;
    exercise
        .map(exercise_redirect)
        .ok_or((StatusCode::NOT_FOUND, "Measurement not found."))
}

#[derive(Deserialize)]
pub(crate) struct LiftNote {
    note: String,
}

pub(crate) async fn save_note(
    State(state): State<Arc<AppState<impl Database, impl Poll, impl Transcribe, impl Builder>>>,
    Path(id): Path<i64>,
    Form(form): Form<LiftNote>,
) -> Result<Redirect, HttpError> {
    let exercise = with_db(state.database.clone(), move |db| {
        db.save_lift_note(id, form.note.trim())
    })
    .await?;
    let exercise = exercise.ok_or((StatusCode::NOT_FOUND, "Measurement not found."))?;
    Ok(measurement_redirect(id, exercise))
}

fn measurement_redirect(id: i64, exercise_id: i64) -> Redirect {
    Redirect::to(&format!("/?exercise={exercise_id}#measurement-{id}"))
}
