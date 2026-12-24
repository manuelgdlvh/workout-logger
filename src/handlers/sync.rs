use std::{fmt::Write, sync::Arc, time::Instant};

use axum::{Form, extract::State, response::Redirect};
use serde::Deserialize;

use crate::{
    Result,
    command::{Builder, Command},
    db::{Database, Import},
    message::{Message, Text},
    poll::Poll,
    state::AppState,
    transcribe::Transcribe,
};

#[derive(Deserialize)]
pub(crate) struct SyncForm {
    exercise: Option<String>,
}

pub(crate) async fn sync(
    State(state): State<Arc<AppState<impl Database, impl Poll, impl Transcribe, impl Builder>>>,
    Form(form): Form<SyncForm>,
) -> Redirect {
    let result = tokio::task::spawn_blocking(move || run(&state))
        .await
        .unwrap_or_else(|error| Err(error.into()));
    let status = match result {
        Ok(Some(0)) => "empty",
        Ok(Some(_)) => "updated",
        Ok(None) => "busy",
        Err(error) => {
            tracing::error!(%error, "Message sync failed");
            "failed"
        }
    };
    let mut location = format!("/?sync_status={status}");
    if let Some(id) = form.exercise.and_then(|id| id.parse::<i64>().ok()) {
        write!(location, "&exercise={id}").unwrap();
    }
    Redirect::to(&location)
}

fn run(
    state: &AppState<impl Database, impl Poll, impl Transcribe, impl Builder>,
) -> Result<Option<usize>> {
    let database = state.database.as_ref();
    let Some(_guard) = database.try_begin_sync()? else {
        return Ok(None);
    };
    let started = Instant::now();
    let source = state.poller.source();
    let mut checkpoint = database.checkpoint(source)?;
    let mut imported = 0;
    let mut processed = 0;
    let mut commands_committed = 0;
    let result = (|| -> Result<()> {
        loop {
            let mut page = state.poller.poll(checkpoint.as_ref())?.peekable();
            if page.peek().is_none() {
                return Ok(());
            }
            for delivery in page {
                let delivery = delivery?;
                let commands =
                    build_commands(&state.transcriber, &state.builder, delivery.messages).map_err(
                        |error| {
                            format!(
                                "could not process message at cursor {}: {error}",
                                delivery.cursor.0
                            )
                        },
                    )?;
                let count = commands.len();
                database
                    .commit(Import {
                        source,
                        previous: checkpoint.as_ref(),
                        cursor: &delivery.cursor,
                        created_at: delivery.created_at,
                        commands,
                    })
                    .map_err(|error| {
                        format!(
                            "could not commit message at cursor {}: {error}",
                            delivery.cursor.0
                        )
                    })?;
                if count == 0 {
                    tracing::debug!(cursor = %delivery.cursor.0, "No workout commands in delivery");
                }
                imported += usize::from(count > 0);
                processed += 1;
                commands_committed += count;
                checkpoint = Some(delivery.cursor);
            }
        }
    })();
    tracing::info!(
        source = source.kind,
        completed = result.is_ok(),
        elapsed_ms = started.elapsed().as_millis(),
        processed,
        imported,
        commands_committed,
        "Message sync summary"
    );
    result?;
    Ok(Some(imported))
}

fn build_commands(
    transcriber: &impl Transcribe,
    builder: &impl Builder,
    messages: Vec<Message>,
) -> Result<Vec<Command>> {
    let texts = message_texts(transcriber, messages)?;
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    builder.build(&texts)
}

fn message_texts(transcriber: &impl Transcribe, messages: Vec<Message>) -> Result<Vec<Text>> {
    let mut audio = Vec::new();
    let mut texts: Vec<_> = messages
        .into_iter()
        .map(|message| match message {
            Message::Text(text) => Some(text),
            Message::Audio(recording) => {
                audio.push(recording);
                None
            }
        })
        .collect();
    if !audio.is_empty() {
        let expected = audio.len();
        let transcripts = transcriber.transcribe(audio)?;
        if transcripts.len() != expected {
            return Err("transcriber returned the wrong number of transcripts".into());
        }
        for (slot, transcript) in texts
            .iter_mut()
            .filter(|slot| slot.is_none())
            .zip(transcripts)
        {
            *slot = Some(transcript);
        }
    }
    Ok(texts
        .into_iter()
        .flatten()
        .filter(|text| !text.content.trim().is_empty())
        .collect())
}

#[cfg(test)]
mod tests {
    use std::{
        env, fs,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::SystemTime,
    };

    use axum::response::IntoResponse;

    use crate::{
        command::{Builder, CreateExercise},
        db::sqlite::Sqlite,
        message::Audio,
        poll::{Cursor, Delivery, Source},
    };

    use super::*;

    struct FixturePoll(Source);

    impl Poll for FixturePoll {
        fn source(&self) -> &Source {
            &self.0
        }

        fn poll<'a>(
            &'a self,
            after: Option<&Cursor>,
        ) -> Result<impl Iterator<Item = Result<Delivery>> + 'a + use<'a>> {
            let ignored = Delivery {
                cursor: Cursor("ignored".into()),
                created_at: 1,
                messages: vec![],
            };
            let workout = Delivery {
                cursor: Cursor("workout".into()),
                created_at: 2,
                messages: vec![
                    Message::Text(Text {
                        content: "Bench".into(),
                    }),
                    Message::Audio(Audio {
                        bytes: b"press".to_vec(),
                    }),
                    Message::Text(Text {
                        content: "paused".into(),
                    }),
                ],
            };
            let page = match after.map(|cursor| cursor.0.as_str()) {
                None => vec![ignored, workout],
                Some("ignored") => vec![workout],
                Some("workout") => vec![],
                _ => return Err("unexpected checkpoint".into()),
            };
            Ok(page.into_iter().map(Ok))
        }
    }

    struct FixtureTranscriber;

    impl Transcribe for FixtureTranscriber {
        fn transcribe(&self, audio: Vec<Audio>) -> Result<Vec<Text>> {
            audio
                .into_iter()
                .map(|audio| {
                    Ok(Text {
                        content: String::from_utf8(audio.bytes)?,
                    })
                })
                .collect()
        }
    }

    struct FixtureBuilder(AtomicBool);

    impl Builder for FixtureBuilder {
        fn build(&self, messages: &[Text]) -> Result<Vec<Command>> {
            if self.0.swap(false, Ordering::Relaxed) {
                return Err("temporary command builder failure".into());
            }
            let name = messages
                .iter()
                .map(|text| text.content.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            Ok(vec![Command::CreateExercise(CreateExercise { name })])
        }
    }

    #[tokio::test]
    async fn manual_sync_retries_and_builds_commands_in_message_order() -> Result<()> {
        let unique = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_nanos();
        let directory =
            env::temp_dir().join(format!("workout-sync-{}-{unique}", std::process::id()));
        fs::create_dir(&directory)?;
        let database = Arc::new(Sqlite::open(&directory.join("workout.sqlite3"))?);
        let state = Arc::new(AppState {
            database: database.clone(),
            poller: FixturePoll(Source {
                kind: "fixture",
                key: "test".into(),
            }),
            transcriber: FixtureTranscriber,
            builder: FixtureBuilder(AtomicBool::new(true)),
        });

        for (status, cursor) in [
            ("failed", "ignored"),
            ("updated", "workout"),
            ("empty", "workout"),
        ] {
            let response = sync(
                State(state.clone()),
                Form(SyncForm {
                    exercise: Some("12".into()),
                }),
            )
            .await
            .into_response();
            assert_eq!(
                response.headers()["location"],
                format!("/?sync_status={status}&exercise=12")
            );
            assert_eq!(
                database.checkpoint(state.poller.source())?,
                Some(Cursor(cursor.into()))
            );
        }
        let exercises = database.exercises()?;
        assert_eq!(exercises.len(), 1);
        assert_eq!(exercises[0].name, "Bench press paused");
        drop(state);
        drop(database);
        fs::remove_file(directory.join("workout.sqlite3"))?;
        fs::remove_file(directory.join("sync.lock"))?;
        fs::remove_dir(directory)?;
        Ok(())
    }
}
