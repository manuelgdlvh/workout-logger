use std::sync::Arc;

use axum::{
    Form,
    extract::{Path, State},
    http::StatusCode,
    response::Redirect,
};
use serde::Deserialize;

use crate::{
    command::Builder,
    db::{Database, valid_exercise_name},
    poll::Poll,
    state::AppState,
    transcribe::Transcribe,
};

use super::{HttpError, exercise_redirect, with_db};

#[derive(Deserialize)]
pub(crate) struct ExerciseEdit {
    name: String,
    notes: String,
}

pub(crate) async fn update(
    State(state): State<Arc<AppState<impl Database, impl Poll, impl Transcribe, impl Builder>>>,
    Path(id): Path<i64>,
    Form(edit): Form<ExerciseEdit>,
) -> Result<Redirect, HttpError> {
    if !valid_exercise_name(&edit.name) {
        return Err((
            StatusCode::BAD_REQUEST,
            "Enter a valid exercise name of up to 120 characters.",
        ));
    }
    let updated = with_db(state.database.clone(), move |db| {
        db.update_exercise(id, &edit.name, &edit.notes)
    })
    .await?;
    if !updated {
        return Err((StatusCode::NOT_FOUND, "Exercise not found."));
    }
    Ok(exercise_redirect(id))
}

pub(crate) async fn delete(
    State(state): State<Arc<AppState<impl Database, impl Poll, impl Transcribe, impl Builder>>>,
    Path(id): Path<i64>,
) -> Result<Redirect, HttpError> {
    if !with_db(state.database.clone(), move |db| db.delete_exercise(id)).await? {
        return Err((StatusCode::NOT_FOUND, "Exercise not found."));
    }
    Ok(Redirect::to("/"))
}
