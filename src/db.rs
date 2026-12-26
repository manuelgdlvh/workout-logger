pub(crate) mod sqlite;

use crate::{
    Result,
    command::Command,
    poll::{Cursor, Source},
};

#[derive(Debug, Default)]
pub(crate) struct Workout {
    pub exercises: Vec<Exercise>,
    pub lifts: Vec<Lift>,
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct Exercise {
    pub id: i64,
    pub name: String,
    pub notes: String,
}

#[derive(Debug)]
pub(crate) struct Lift {
    pub id: i64,
    pub exercise_id: i64,
    pub created_at: i64,
    pub weight_kg: f64,
    pub series: Vec<Serie>,
    pub rir: Option<u8>,
    pub notes: String,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Serie {
    pub reps: u16,
    pub weight_kg: f64,
}

impl Serie {
    fn is_valid(&self) -> bool {
        self.weight_kg.is_finite() && self.weight_kg >= 0.0 && self.reps > 0
    }
}

pub(crate) struct Import<'a> {
    pub source: &'a Source,
    pub previous: Option<&'a Cursor>,
    pub cursor: &'a Cursor,
    pub created_at: i64,
    pub commands: Vec<Command>,
}

pub(crate) trait Database: Send + Sync + 'static {
    /// Owns the exclusive sync lock until dropped.
    type SyncGuard;

    fn try_begin_sync(&self) -> Result<Option<Self::SyncGuard>>;
    fn checkpoint(&self, source: &Source) -> Result<Option<Cursor>>;
    /// Compare the checkpoint and commit the new checkpoint and commands atomically.
    fn commit(&self, import: Import<'_>) -> Result<()>;
    fn exercises(&self) -> Result<Vec<Exercise>>;
    fn workout(&self) -> Result<Workout>;
    fn update_exercise(&self, id: i64, name: &str, notes: &str) -> Result<bool>;
    fn delete_exercise(&self, id: i64) -> Result<bool>;
    fn update_lift_exercise(&self, id: i64, exercise_id: i64) -> Result<bool>;
    fn delete_lift(&self, id: i64) -> Result<Option<i64>>;
    fn save_lift_note(&self, id: i64, note: &str) -> Result<Option<i64>>;
}

#[derive(Debug)]
pub(crate) struct DuplicateExerciseName;

impl std::fmt::Display for DuplicateExerciseName {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("an exercise with that name already exists")
    }
}

impl std::error::Error for DuplicateExerciseName {}

#[derive(Debug)]
pub(crate) struct ExerciseNotFound;

impl std::fmt::Display for ExerciseNotFound {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("exercise not found")
    }
}

impl std::error::Error for ExerciseNotFound {}

fn display_name(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn valid_exercise_name(name: &str) -> bool {
    let name = display_name(name);
    !name.is_empty() && name.chars().count() <= 120 && !name.chars().any(char::is_control)
}
