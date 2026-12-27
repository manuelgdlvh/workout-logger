pub(crate) mod exercise;
pub(crate) mod home;
pub(crate) mod lift;
pub(crate) mod sync;

use std::{net::Ipv4Addr, sync::Arc};

use axum::{
    extract::{Request, State},
    http::{StatusCode, header, uri::Authority},
    middleware::Next,
    response::{Redirect, Response},
};

use crate::db::{Database, DuplicateExerciseName, ExerciseNotFound, InvalidDateRange};

type HttpError = (StatusCode, &'static str);

pub(crate) async fn check_origin(
    State(hostname): State<Option<String>>,
    request: Request,
    next: Next,
) -> Result<Response, HttpError> {
    if !is_dashboard_origin(&request, hostname.as_deref()) {
        return Err((
            StatusCode::FORBIDDEN,
            "Submit changes from the workout dashboard.",
        ));
    }
    Ok(next.run(request).await)
}

fn is_dashboard_origin(request: &Request, hostname: Option<&str>) -> bool {
    let authority = request.uri().authority().cloned().or_else(|| {
        request
            .headers()
            .get(header::HOST)?
            .to_str()
            .ok()?
            .parse::<Authority>()
            .ok()
    });
    let Some(authority) = authority else {
        return false;
    };
    let host = authority.host();
    let allowed_host = host.eq_ignore_ascii_case("localhost")
        || host.parse::<Ipv4Addr>().is_ok()
        || hostname.is_some_and(|hostname| host.eq_ignore_ascii_case(hostname));
    allowed_host
        && request
            .headers()
            .get(header::ORIGIN)
            .and_then(|origin| origin.to_str().ok()?.strip_prefix("http://"))
            .is_some_and(|origin| origin.eq_ignore_ascii_case(authority.as_str()))
}

async fn with_db<D: Database, T: Send + 'static>(
    database: Arc<D>,
    operation: impl FnOnce(&D) -> crate::Result<T> + Send + 'static,
) -> Result<T, HttpError> {
    tokio::task::spawn_blocking(move || operation(database.as_ref()))
        .await
        .map_err(|error| database_error(error.into()))?
        .map_err(database_error)
}

fn database_error(error: Box<dyn std::error::Error + Send + Sync>) -> HttpError {
    if let Some(error) = error.downcast_ref::<InvalidDateRange>() {
        return (StatusCode::BAD_REQUEST, error.0);
    }
    if error.is::<DuplicateExerciseName>() {
        return (
            StatusCode::CONFLICT,
            "An exercise with that name already exists.",
        );
    }
    if error.is::<ExerciseNotFound>() {
        return (StatusCode::NOT_FOUND, "Exercise not found.");
    }
    tracing::error!(%error, "Dashboard database operation failed");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "The database operation failed.",
    )
}

fn exercise_redirect(id: i64) -> Redirect {
    Redirect::to(&format!("/?exercise={id}"))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;

    use super::*;

    #[test]
    fn checks_origins_for_loopback_lan_and_mdns_addresses() {
        let allowed = |host, origin| {
            let request = Request::builder()
                .header(header::HOST, host)
                .header(header::ORIGIN, origin)
                .body(Body::empty())
                .unwrap();
            is_dashboard_origin(&request, Some("workout.local"))
        };
        assert!(allowed("localhost:3000", "http://localhost:3000"));
        assert!(allowed("192.168.1.87:3000", "http://192.168.1.87:3000"));
        assert!(allowed("workout.local:3000", "http://workout.local:3000"));
        assert!(!allowed("localhost:3000", "http://localhost:8000"));
        assert!(!allowed("192.168.1.87:3000", "http://192.168.1.88:3000"));
        assert!(!allowed("other.example:3000", "http://other.example:3000"));
    }
}
