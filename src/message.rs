pub(crate) struct Audio {
    pub bytes: Vec<u8>,
}

pub(crate) struct Text {
    pub content: String,
}

pub(crate) enum Message {
    Audio(Audio),
    Text(Text),
}
