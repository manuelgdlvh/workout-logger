pub(crate) mod faster_whisper;

use crate::{
    Result,
    message::{Audio, Text},
};

pub(crate) trait Transcribe: Send + Sync + 'static {
    /// Return one text per recording, in input order. Silence produces empty text.
    fn transcribe(&self, audio: Vec<Audio>) -> Result<Vec<Text>>;
}
