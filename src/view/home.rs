use std::{collections::BTreeMap, fmt::Write};

use axum::response::Html;

use crate::db::Workout;

pub(crate) fn view(workout: &Workout, sync_status: Option<&str>) -> Html<String> {
    let sync_message = match sync_status {
        Some("updated") => "Sync complete. New workouts imported.",
        Some("empty") => "Sync complete. No new workouts found.",
        Some("busy") => "A sync is already running. Refresh the dashboard when it finishes.",
        Some("failed") => "Sync failed. Try again or check the app log for details.",
        _ => "",
    };
    let names: BTreeMap<_, _> = workout
        .exercises
        .iter()
        .map(|exercise| (exercise.id, escape_html(&exercise.name)))
        .collect();
    let mut options = String::new();
    let mut editors = String::new();
    for exercise in &workout.exercises {
        let id = exercise.id;
        let name = &names[&id];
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

    let mut measurements = String::new();
    let mut lifts: Vec<_> = workout.lifts.iter().collect();
    lifts.sort_by_key(|lift| std::cmp::Reverse((lift.created_at, lift.id)));
    for lift in lifts {
        let Some(name) = names.get(&lift.exercise_id) else {
            continue;
        };
        let reps: u64 = lift.series.iter().map(|set| u64::from(set.reps)).sum();
        let sets: Vec<_> = lift
            .series
            .iter()
            .map(|set| format!("{} reps × {} kg", set.reps, weight_label(set.weight_kg)))
            .collect();
        let rir = match lift.rir {
            Some(count) => format!("<span>{count} reps in reserve</span>"),
            None => String::new(),
        };
        let notes = escape_html(&lift.notes);
        let note_action = if lift.notes.is_empty() {
            "Add note"
        } else {
            "Edit note"
        };
        let mut exercise_options = String::new();
        for exercise in &workout.exercises {
            let id = exercise.id;
            let name = &names[&id];
            let selected = if id == lift.exercise_id {
                " selected"
            } else {
                ""
            };
            write!(
                exercise_options,
                r#"<option value="{id}"{selected}>{name}</option>"#
            )
            .unwrap();
        }
        write!(
            measurements,
            r#"<li id="measurement-{id}" class="measurement" data-id="{id}" data-exercise="{}" data-timestamp="{}" data-weight="{}" data-sets="{}" data-reps="{reps}">
                <div class="measurement-heading"><h3>{name}</h3><span class="measurement-weight">{} kg</span></div>
                <div class="measurement-meta"><time>Measurement {id}</time>{rir}</div>
                <p class="measurement-sets">{}</p>
                <p class="measurement-notes">{notes}</p>
                <details class="measurement-editor">
                    <summary>Change exercise</summary>
                    <form method="post" action="/lifts/{id}/edit">
                        <label>Exercise <select name="exercise_id" required>{exercise_options}</select></label>
                        <button class="action" type="submit">Save exercise</button>
                    </form>
                </details>
                <details class="measurement-editor">
                    <summary>{note_action}</summary>
                    <form method="post" action="/lifts/{id}/notes">
                        <label>Note <textarea name="note" rows="2">
{notes}</textarea></label>
                        <button class="action" type="submit">Save note</button>
                    </form>
                </details>
                <form method="post" action="/lifts/{id}/delete" data-confirm="Delete this measurement?">
                    <button class="action danger" type="submit">Delete measurement</button>
                </form>
            </li>"#,
            lift.exercise_id, lift.created_at, lift.weight_kg, lift.series.len(),
            weight_label(lift.weight_kg), sets.join(" · "), id = lift.id,
        ).unwrap();
    }

    Html(
        include_str!("charts.html")
            .replace("<!-- SYNC_STATUS -->", sync_message)
            .replace("<!-- EXERCISE_OPTIONS -->", &options)
            .replace("<!-- EXERCISE_EDITORS -->", &editors)
            .replace("<!-- MEASUREMENTS -->", &measurements),
    )
}

fn weight_label(weight: f64) -> String {
    format!("{weight:.2}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .into()
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
