CREATE TABLE exercises (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    name_key TEXT NOT NULL UNIQUE,
    notes TEXT NOT NULL DEFAULT ''
) STRICT;

CREATE TABLE lifts (
    id INTEGER PRIMARY KEY,
    exercise_id INTEGER NOT NULL REFERENCES exercises(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    weight_kg REAL NOT NULL CHECK (weight_kg >= 0),
    rir INTEGER CHECK (rir BETWEEN 0 AND 255),
    notes TEXT NOT NULL DEFAULT ''
) STRICT;

CREATE INDEX lifts_exercise_date ON lifts(exercise_id, created_at, id);
CREATE INDEX lifts_date ON lifts(created_at, id);

CREATE TABLE lift_sets (
    lift_id INTEGER NOT NULL REFERENCES lifts(id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position >= 0),
    reps INTEGER NOT NULL CHECK (reps BETWEEN 1 AND 65535),
    weight_kg REAL NOT NULL CHECK (weight_kg >= 0),
    PRIMARY KEY (lift_id, position)
) STRICT;

CREATE TABLE sync_checkpoint (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    source_kind TEXT NOT NULL,
    source_key TEXT NOT NULL,
    cursor TEXT
) STRICT;
