use std::fmt::Write;

use axum::response::Html;

use crate::db::Exercise;

pub(crate) fn view(exercises: &[Exercise], sync_status: Option<&str>) -> Html<String> {
    let sync_message = match sync_status {
        Some("updated") => "Sync complete. New workouts imported.",
        Some("empty") => "Sync complete. No new workouts found.",
        Some("busy") => "A sync is already running. Refresh the dashboard when it finishes.",
        Some("failed") => "Sync failed. Try again or check the app log for details.",
        _ => "",
    };
    let mut options = String::new();
    let mut editors = String::new();
    for exercise in exercises {
        let id = exercise.id;
        let name = escape_html(&exercise.name);
        let notes = escape_html(&exercise.notes);
        write!(options, r#"<option value="{id}">{name}</option>"#).unwrap();
        write!(
            editors,
            r#"<div class="exercise-editor" data-exercise="{id}" hidden>
                <form method="post" action="/exercises/{id}/edit">
                    <label>Name <input name="name" value="{name}" maxlength="120" required></label>
                    <label>Notes <textarea name="notes" rows="3">
{notes}</textarea></label>
                    <button class="action" type="submit">Save exercise</button>
                </form>
                <form method="post" action="/exercises/{id}/delete" data-confirm="Delete this exercise and all its measurements?">
                    <button class="action danger" type="submit">Delete exercise and measurements</button>
                </form>
            </div>"#
        )
        .unwrap();
    }

    Html(
        include_str!("charts.html")
            .replace("<!-- SYNC_STATUS -->", sync_message)
            .replace("<!-- EXERCISE_OPTIONS -->", &options)
            .replace("<!-- EXERCISE_EDITORS -->", &editors),
    )
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
