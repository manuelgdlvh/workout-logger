use std::{
    fs::{File, OpenOptions, TryLockError},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    time::Duration,
};

use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
};

use crate::{
    Result,
    command::{AddLiftMeasurement, Command, CreateExercise},
    poll::{Cursor, Source},
};

use super::{
    Database, DateRange, DuplicateExerciseName, Exercise, ExerciseNotFound, Import,
    InvalidDateRange, Lift, Progress, Serie, display_name, valid_exercise_name,
};

pub(crate) struct Sqlite {
    connection: Mutex<Connection>,
    lock_path: PathBuf,
}

impl Sqlite {
    pub fn open(path: &Path) -> Result<Self> {
        let mut connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        )?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.pragma_update(None, "foreign_keys", true)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let tables: (i64, i64) = transaction.query_row(
            "SELECT count(*), count(*) FILTER (
                 WHERE name IN ('exercises', 'lifts', 'lift_sets', 'sync_checkpoint')
             )
             FROM sqlite_schema WHERE type = 'table' AND name NOT GLOB 'sqlite_*'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        match tables {
            (0, 0) => transaction.execute_batch(include_str!("schema.sql"))?,
            (_, 4) => transaction
                .execute_batch("CREATE INDEX IF NOT EXISTS lifts_date ON lifts(created_at, id)")?,
            _ => {
                return Err(
                    format!("unsupported workout database schema at {}", path.display()).into(),
                );
            }
        }
        transaction.commit()?;
        Ok(Self {
            connection: Mutex::new(connection),
            lock_path: path.with_file_name("sync.lock"),
        })
    }

    fn connection(&self) -> Result<MutexGuard<'_, Connection>> {
        self.connection
            .lock()
            .map_err(|_| "database lock poisoned".into())
    }
}

impl Database for Sqlite {
    type SyncGuard = File;

    fn try_begin_sync(&self) -> Result<Option<Self::SyncGuard>> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&self.lock_path)?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(lock)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    fn checkpoint(&self, source: &Source) -> Result<Option<Cursor>> {
        let connection = self.connection()?;
        connection.execute(
            "INSERT INTO sync_checkpoint (id, source_kind, source_key) VALUES (1, ?1, ?2)
             ON CONFLICT(id) DO NOTHING",
            params![source.kind, source.key],
        )?;
        let (kind, key, cursor) = connection.query_row(
            "SELECT source_kind, source_key, cursor FROM sync_checkpoint WHERE id = 1",
            [],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            },
        )?;
        if kind != source.kind || key != source.key {
            return Err("database belongs to a different message source; set a different data_dir in config.toml".into());
        }
        Ok(cursor.map(Cursor))
    }

    fn commit(&self, import: Import<'_>) -> Result<()> {
        if import.previous == Some(import.cursor) {
            return Err("the message cursor did not advance".into());
        }
        let mut connection = self.connection()?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = transaction.execute(
            "UPDATE sync_checkpoint SET cursor = ?1
             WHERE id = 1 AND source_kind = ?2 AND source_key = ?3 AND cursor IS ?4",
            params![
                import.cursor.0,
                import.source.kind,
                import.source.key,
                import.previous.map(|cursor| cursor.0.as_str()),
            ],
        )?;
        if changed != 1 {
            return Err("the message checkpoint changed during sync".into());
        }
        for command in import.commands {
            apply(&transaction, command, import.created_at)?;
        }
        transaction.commit()?;
        Ok(())
    }

    fn exercises(&self) -> Result<Vec<Exercise>> {
        let connection = self.connection()?;
        exercises(&connection)
    }

    fn update_exercise(&self, id: i64, name: &str, notes: &str) -> Result<bool> {
        let name = display_name(name);
        let result = self.connection()?.execute(
            "UPDATE exercises SET name = ?1, name_key = ?2, notes = ?3 WHERE id = ?4",
            params![name, name.to_lowercase(), notes, id],
        );
        match result {
            Err(rusqlite::Error::SqliteFailure(code, _))
                if code.extended_code.get() == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE =>
            {
                Err(DuplicateExerciseName.into())
            }
            result => Ok(result? == 1),
        }
    }

    fn delete_exercise(&self, id: i64) -> Result<bool> {
        Ok(self
            .connection()?
            .execute("DELETE FROM exercises WHERE id = ?1", [id])?
            == 1)
    }

    fn update_lift_exercise(&self, id: i64, exercise_id: i64) -> Result<bool> {
        let result = self.connection()?.execute(
            "UPDATE lifts SET exercise_id = ?2 WHERE id = ?1",
            params![id, exercise_id],
        );
        match result {
            Err(rusqlite::Error::SqliteFailure(code, _))
                if code.extended_code.get() == rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY =>
            {
                Err(ExerciseNotFound.into())
            }
            result => Ok(result? == 1),
        }
    }

    fn delete_lift(&self, id: i64) -> Result<Option<i64>> {
        Ok(self
            .connection()?
            .query_row(
                "DELETE FROM lifts WHERE id = ?1 RETURNING exercise_id",
                [id],
                |row| row.get(0),
            )
            .optional()?)
    }

    fn save_lift_note(&self, id: i64, note: &str) -> Result<Option<i64>> {
        Ok(self
            .connection()?
            .query_row(
                "UPDATE lifts SET notes = ?2 WHERE id = ?1 RETURNING exercise_id",
                params![id, note],
                |row| row.get(0),
            )
            .optional()?)
    }

    fn lifts_by_date(&self, range: DateRange) -> Result<Vec<Lift>> {
        let connection = self.connection()?;
        let (start, end) = date_bounds(&connection, &range)?;
        read_lifts(
            &connection,
            "WHERE l.created_at >= ?1 AND l.created_at < ?2 ORDER BY l.id, s.position",
            params![start, end],
        )
    }

    fn progress(
        &self,
        exercise_id: Option<i64>,
        range: DateRange,
        measurement_id: Option<i64>,
    ) -> Result<Progress> {
        let connection = self.connection()?;
        let (mut start, mut end) = date_bounds(&connection, &range)?;
        let exercise_id = match exercise_id {
            Some(id) => Some(id),
            None => connection
                .query_row(
                    "SELECT exercise_id FROM lifts WHERE created_at >= ?1 AND created_at < ?2
                     ORDER BY created_at DESC, id DESC LIMIT 1",
                    params![start, end],
                    |row| row.get::<_, i64>(0),
                )
                .optional()?,
        };
        let Some(exercise_id) = exercise_id else {
            return Ok(Progress {
                exercise_id: None,
                lifts: Vec::new(),
            });
        };
        if let Some(id) = measurement_id {
            let timestamp = connection
                .query_row(
                    "SELECT created_at FROM lifts WHERE id = ?1 AND exercise_id = ?2",
                    params![id, exercise_id],
                    |row| row.get::<_, i64>(0),
                )
                .optional()?;
            if let Some(timestamp) = timestamp {
                start = start.min(timestamp);
                end = end.max(timestamp.saturating_add(1));
            }
        }
        let lifts = read_lifts(
            &connection,
            "WHERE l.exercise_id = ?1 AND l.created_at >= ?2 AND l.created_at < ?3
             ORDER BY l.created_at DESC, l.id DESC, s.position",
            params![exercise_id, start, end],
        )?;
        Ok(Progress {
            exercise_id: Some(exercise_id.to_string()),
            lifts,
        })
    }
}

fn date_bounds(connection: &Connection, range: &DateRange) -> Result<(i64, i64)> {
    const DAY: i64 = 86_400;
    let midnight = |date: &str, offset: i16| -> Result<i64> {
        if !(-1440..=1440).contains(&offset) {
            return Err(InvalidDateRange("Date offsets must be within 24 hours.").into());
        }
        let start = connection.query_row(
            "SELECT CASE WHEN date(?1, '+0 days') = ?1 THEN unixepoch(?1) END",
            [date],
            |row| row.get::<_, Option<i64>>(0),
        )?;
        let start = start.ok_or(InvalidDateRange("Use valid dates in YYYY-MM-DD format."))?;
        Ok(start - i64::from(offset) * 60)
    };
    let start = range
        .from
        .as_deref()
        .map(|from| midnight(from, range.from_offset))
        .transpose()?
        .unwrap_or(i64::MIN);
    let end = range
        .to
        .as_deref()
        .map(|to| midnight(to, range.to_offset).map(|midnight| midnight + DAY))
        .transpose()?
        .unwrap_or(i64::MAX);
    if start > end || matches!((&range.from, &range.to), (Some(from), Some(to)) if from > to) {
        return Err(InvalidDateRange("The start date must be on or before the end date.").into());
    }
    Ok((start, end))
}

fn read_lifts(
    connection: &Connection,
    filter: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<Lift>> {
    let mut query = connection.prepare_cached(&format!(
        "SELECT l.id, l.exercise_id, l.created_at, l.weight_kg, l.rir, l.notes,
                s.reps, s.weight_kg
         FROM lifts l JOIN lift_sets s ON s.lift_id = l.id
         {filter}"
    ))?;
    let mut rows = query.query(params)?;
    let mut lifts: Vec<Lift> = Vec::new();
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        if lifts.last().is_none_or(|lift| lift.id != id) {
            lifts.push(Lift {
                id,
                exercise_id: row.get(1)?,
                created_at: row.get(2)?,
                weight_kg: row.get(3)?,
                rir: row.get(4)?,
                notes: row.get(5)?,
                series: Vec::new(),
            });
        }
        lifts
            .last_mut()
            .expect("lift for the current set")
            .series
            .push(Serie {
                reps: row.get(6)?,
                weight_kg: row.get(7)?,
            });
    }
    Ok(lifts)
}

fn exercise_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Exercise> {
    Ok(Exercise {
        id: row.get(0)?,
        name: row.get(1)?,
        notes: row.get(2)?,
    })
}

fn exercises(connection: &Connection) -> Result<Vec<Exercise>> {
    let mut query =
        connection.prepare("SELECT id, name, notes FROM exercises ORDER BY name_key")?;
    let exercises = query.query_map([], exercise_row)?;
    Ok(exercises.collect::<rusqlite::Result<_>>()?)
}

fn name_key(name: &str) -> String {
    display_name(name).to_lowercase()
}

fn apply(transaction: &Transaction<'_>, command: Command, created_at: i64) -> Result<()> {
    match command {
        Command::CreateExercise(CreateExercise { name }) => {
            if !valid_exercise_name(&name) {
                return Err("invalid exercise name".into());
            }
            let name = display_name(&name);
            transaction.execute(
                "INSERT INTO exercises (name, name_key) VALUES (?1, ?2) ON CONFLICT(name_key) DO NOTHING",
                params![name, name.to_lowercase()],
            )?;
        }
        Command::AddLiftMeasurement(AddLiftMeasurement {
            name,
            series,
            rir,
            notes,
        }) => {
            if series.is_empty() || !series.iter().all(Serie::is_valid) {
                return Err("lift measurement must have valid sets".into());
            }
            let exercise_id: i64 = transaction
                .query_row(
                    "SELECT id FROM exercises WHERE name_key = ?1",
                    [name_key(&name)],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or("lift measurement refers to an exercise outside the catalog")?;
            let weight_kg = series.iter().map(|set| set.weight_kg).fold(0.0, f64::max);
            let lift_id = transaction.query_row(
                "INSERT INTO lifts (exercise_id, created_at, weight_kg, rir, notes)
                 VALUES (?1, ?2, ?3, ?4, ?5) RETURNING id",
                params![
                    exercise_id,
                    created_at,
                    weight_kg,
                    rir,
                    notes.as_deref().unwrap_or("").trim()
                ],
                |row| row.get::<_, i64>(0),
            )?;
            let mut add_set = transaction.prepare_cached(
                "INSERT INTO lift_sets (lift_id, position, reps, weight_kg)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (position, set) in (0_i64..).zip(series) {
                add_set.execute(params![lift_id, position, set.reps, set.weight_kg])?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{env, fs, time::SystemTime};

    use super::*;

    #[test]
    fn date_bounds_use_local_midnights_and_reject_invalid_dates() -> Result<()> {
        let connection = Connection::open_in_memory()?;
        let day = DateRange {
            from: Some("2025-03-30".into()),
            to: Some("2025-03-30".into()),
            from_offset: 60,
            to_offset: 120,
        };
        let (start, end) = date_bounds(&connection, &day)?;
        assert_eq!(end - start, 23 * 3600);

        for from in ["2025-02-29", "2025-03-31"] {
            let range = DateRange {
                from: Some(from.into()),
                to: day.to.clone(),
                ..DateRange::default()
            };
            assert!(
                date_bounds(&connection, &range)
                    .unwrap_err()
                    .is::<InvalidDateRange>()
            );
        }
        Ok(())
    }

    #[test]
    fn refuses_incomplete_schema_without_creating_tables() -> Result<()> {
        let unique = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_nanos();
        let path = env::temp_dir().join(format!(
            "workout-partial-{}-{unique}.sqlite3",
            std::process::id()
        ));
        let connection = Connection::open(&path)?;
        connection.execute("CREATE TABLE exercises (id INTEGER PRIMARY KEY)", [])?;
        assert!(Sqlite::open(&path).is_err());
        let tables: i64 = connection.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type = 'table'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(tables, 1);
        drop(connection);
        fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn persists_lifts_and_offset_together_across_restarts() -> Result<()> {
        let unique = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_nanos();
        let path = env::temp_dir().join(format!("workout-{}-{unique}.sqlite3", std::process::id()));
        let database = Sqlite::open(&path)?;
        let source = Source {
            kind: "telegram",
            key: "7:-100".into(),
        };
        let next = Cursor("11".into());
        let last = Cursor("12".into());
        assert_eq!(database.checkpoint(&source)?, None);
        assert!(
            database
                .checkpoint(&Source {
                    kind: "telegram",
                    key: "7:-5".into()
                })
                .is_err()
        );

        let create = |name: &str| Command::CreateExercise(CreateExercise { name: name.into() });
        let measure = |name: &str| {
            Command::AddLiftMeasurement(AddLiftMeasurement {
                name: name.into(),
                series: vec![
                    Serie {
                        reps: 5,
                        weight_kg: 62.5,
                    },
                    Serie {
                        reps: 1,
                        weight_kg: 20.0,
                    },
                ],
                rir: Some(2),
                notes: None,
            })
        };
        let commit = |database: &Sqlite, previous, cursor, commands| {
            database.commit(Import {
                source: &source,
                previous,
                cursor,
                created_at: 1700000000,
                commands,
            })
        };
        commit(
            &database,
            None,
            &next,
            vec![
                create("Bench Press"),
                create(" BENCH  press "),
                serde_json::from_str(
                    r#"{"command":"add_lift_measurement","name":"bench press",
                        "series":[{"reps":5,"weight_kg":62.5},{"reps":1,"weight_kg":20}],
                        "rir":2,"notes":"Shoulder discomfort"}"#,
                )?,
            ],
        )?;
        assert!(
            commit(
                &database,
                Some(&next),
                &last,
                vec![create("Deadlift"), measure("Unknown")],
            )
            .is_err()
        );
        drop(database);

        let database = Sqlite::open(&path)?;
        assert_eq!(database.checkpoint(&source)?, Some(Cursor("11".into())));

        let date = || DateRange {
            from: Some("2023-11-14".into()),
            to: Some("2023-11-14".into()),
            ..DateRange::default()
        };
        let exercises = database.exercises()?;
        let saved = database.lifts_by_date(date())?;
        assert_eq!(exercises.len(), 1);
        assert_eq!(exercises[0].name, "Bench Press");
        assert_eq!(saved.len(), 1);
        let lift = &saved[0];
        assert_eq!(lift.exercise_id, exercises[0].id);
        assert_eq!(lift.created_at, 1700000000);
        assert_eq!(lift.weight_kg, 62.5);
        assert_eq!(lift.rir, Some(2));
        assert_eq!(lift.notes, "Shoulder discomfort");
        assert_eq!(
            database.save_lift_note(lift.id, "Use a narrower grip & pause")?,
            Some(lift.exercise_id)
        );
        assert!(matches!(
            lift.series.as_slice(),
            [
                Serie {
                    reps: 5,
                    weight_kg: 62.5
                },
                Serie {
                    reps: 1,
                    weight_kg: 20.0
                },
            ]
        ));
        commit(
            &database,
            Some(&next),
            &last,
            vec![create("Deadlift"), measure("Deadlift")],
        )?;
        assert!(commit(&database, Some(&next), &last, vec![measure("Deadlift")]).is_err());
        drop(database);

        let database = Sqlite::open(&path)?;
        let lifts = database.lifts_by_date(date())?;
        assert_eq!(lifts.len(), 2);
        assert_eq!(lifts[0].notes, "Use a narrower grip & pause");
        assert!(lifts[1].notes.is_empty());
        let lift = &lifts[1];
        assert_eq!(
            database.save_lift_note(lift.id, "Slow descent")?,
            Some(lift.exercise_id)
        );
        assert_eq!(database.lifts_by_date(date())?[1].notes, "Slow descent");
        assert_eq!(
            database.save_lift_note(lift.id, "")?,
            Some(lift.exercise_id)
        );
        assert!(database.lifts_by_date(date())?[1].notes.is_empty());
        let axum::response::Html(html) =
            crate::view::home::view(&database.exercises()?, Some("updated"));
        assert!(html.contains(r#"method="post" action="/sync""#));
        assert!(html.contains(r#"aria-label="Sync""#));
        assert!(html.contains("Sync complete. New workouts imported."));
        assert!(html.contains(r#"<script src="/charts.js" defer></script>"#));
        assert!(!html.contains("Use a narrower grip"));
        assert!(!html.contains("62.5"));

        let bench_lift = &lifts[0];
        let deadlift_id = lift.exercise_id;
        let progress = database.progress(Some(bench_lift.exercise_id), date(), None)?;
        assert_eq!(progress.lifts.len(), 1);
        assert_eq!(progress.lifts[0].id, bench_lift.id);
        let default = database.progress(None, date(), None)?;
        assert_eq!(default.exercise_id, Some(deadlift_id.to_string()));
        assert_eq!(default.lifts.len(), 1);
        let next_day = || DateRange {
            from: Some("2023-11-15".into()),
            to: Some("2023-11-15".into()),
            ..DateRange::default()
        };
        assert!(database.lifts_by_date(next_day())?.is_empty());
        assert!(
            database
                .progress(Some(bench_lift.exercise_id), next_day(), None)?
                .lifts
                .is_empty()
        );
        let linked = database.progress(
            Some(bench_lift.exercise_id),
            next_day(),
            Some(bench_lift.id),
        )?;
        assert_eq!(linked.lifts[0].id, bench_lift.id);
        let local = database.lifts_by_date(DateRange {
            from_offset: 120,
            to_offset: 120,
            ..next_day()
        })?;
        assert_eq!(local.len(), 2);
        assert!(
            database
                .update_lift_exercise(bench_lift.id, i64::MAX)
                .unwrap_err()
                .is::<ExerciseNotFound>()
        );
        assert_eq!(
            database.lifts_by_date(date())?[0].exercise_id,
            bench_lift.exercise_id
        );
        assert!(!database.update_lift_exercise(i64::MAX, deadlift_id)?);
        assert!(database.update_lift_exercise(bench_lift.id, deadlift_id)?);
        assert!(database.delete_exercise(bench_lift.exercise_id)?);
        drop(database);

        let database = Sqlite::open(&path)?;
        let updated = database.lifts_by_date(date())?;
        assert_eq!(updated.len(), 2);
        let moved = updated
            .iter()
            .find(|lift| lift.id == bench_lift.id)
            .unwrap();
        assert_eq!(moved.exercise_id, deadlift_id);
        assert_eq!(moved.created_at, bench_lift.created_at);
        assert_eq!(moved.weight_kg, bench_lift.weight_kg);
        assert_eq!(moved.rir, bench_lift.rir);
        assert_eq!(moved.notes, bench_lift.notes);
        let sets = |lift: &Lift| {
            lift.series
                .iter()
                .map(|set| (set.reps, set.weight_kg))
                .collect::<Vec<_>>()
        };
        assert_eq!(sets(moved), sets(bench_lift));
        drop(database);
        fs::remove_file(path)?;
        Ok(())
    }
}
