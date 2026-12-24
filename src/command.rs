pub(crate) mod codex;

use serde::Deserialize;

use crate::{Result, db::Serie, message::Text};

pub(crate) trait Builder: Send + Sync + 'static {
    fn build(&self, messages: &[Text]) -> Result<Vec<Command>>;
}

#[derive(Debug, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub(crate) enum Command {
    CreateExercise(CreateExercise),
    AddLiftMeasurement(AddLiftMeasurement),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateExercise {
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AddLiftMeasurement {
    pub name: String,
    pub series: Vec<Serie>,
    pub rir: Option<u8>,
    pub notes: Option<String>,
}
