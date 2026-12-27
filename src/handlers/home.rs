use std::sync::Arc;

use axum::{
    extract::{Query, State},
    http::header,
    response::Html,
};
use serde::Deserialize;

use crate::{
    command::Builder, db::Database, poll::Poll, state::AppState, transcribe::Transcribe, view,
};

use super::{HttpError, with_db};

#[derive(Deserialize)]
pub(crate) struct DashboardQuery {
    sync_status: Option<String>,
}

pub(crate) async fn show(
    State(state): State<Arc<AppState<impl Database, impl Poll, impl Transcribe, impl Builder>>>,
    Query(query): Query<DashboardQuery>,
) -> Result<Html<String>, HttpError> {
    let exercises = with_db(state.database.clone(), |db| db.exercises()).await?;
    Ok(view::home::view(&exercises, query.sync_status.as_deref()))
}

pub(crate) async fn script() -> ([(header::HeaderName, &'static str); 1], &'static str) {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../view/charts.js"),
    )
}
