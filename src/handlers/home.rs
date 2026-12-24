use std::sync::Arc;

use axum::{
    extract::{Query, State},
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
    let workout = with_db(state.database.clone(), |db| db.workout()).await?;
    Ok(view::home::view(&workout, query.sync_status.as_deref()))
}
