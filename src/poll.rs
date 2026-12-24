pub(crate) mod telegram;

use crate::{Result, message::Message};

pub(crate) struct Source {
    pub kind: &'static str,
    pub key: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Cursor(pub String);

/// One source event. Ignored events still have a cursor so they can be acknowledged.
pub(crate) struct Delivery {
    pub cursor: Cursor,
    pub created_at: i64,
    pub messages: Vec<Message>,
}

pub(crate) trait Poll: Send + Sync + 'static {
    fn source(&self) -> &Source;

    /// Fetch one page after the committed cursor. Resolve each delivery on demand.
    fn poll<'a>(
        &'a self,
        after: Option<&Cursor>,
    ) -> Result<impl Iterator<Item = Result<Delivery>> + 'a + use<'a, Self>>;
}
