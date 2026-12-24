use std::{
    io::Write,
    process::{Command, Stdio},
};

use serde::{Deserialize, de::DeserializeOwned};

use crate::{
    Result,
    message::{Audio, Message, Text},
};

use super::{Cursor, Delivery, Poll, Source};

pub(crate) struct Telegram {
    token: String,
    chat_id: i64,
    source: Source,
}

#[derive(Deserialize)]
struct Update {
    update_id: i64,
    message: Option<TelegramMessage>,
}

#[derive(Deserialize)]
struct TelegramMessage {
    chat: Chat,
    date: i64,
    text: Option<String>,
    voice: Option<TelegramAudio>,
    audio: Option<TelegramAudio>,
}

#[derive(Deserialize)]
struct Chat {
    id: i64,
}

#[derive(Deserialize)]
struct TelegramAudio {
    file_id: String,
}

#[derive(Deserialize)]
struct TelegramResponse<T> {
    ok: bool,
    result: Option<T>,
    error_code: Option<u16>,
}

impl Telegram {
    pub(crate) fn new(token: String, chat_id: i64) -> Result<Self> {
        let (bot_id, secret) = token.split_once(':').ok_or("invalid Telegram bot token")?;
        let bot_id: i64 = bot_id.parse().map_err(|_| "invalid Telegram bot ID")?;
        if secret.is_empty()
            || !secret
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
        {
            return Err("invalid Telegram bot token".into());
        }
        if chat_id >= 0 {
            return Err("telegram.chat_id must be a negative group ID".into());
        }
        Ok(Self {
            token,
            chat_id,
            source: Source {
                kind: "telegram",
                key: format!("{bot_id}:{chat_id}"),
            },
        })
    }

    fn request<T: DeserializeOwned>(&self, endpoint: &str, query: &[String]) -> Result<T> {
        let url = format!("https://api.telegram.org/bot{}/{}", self.token, endpoint);
        let body = curl(endpoint, &url, query)?;
        let response: TelegramResponse<T> = serde_json::from_slice(&body).map_err(|error| {
            format!(
                "invalid Telegram {endpoint} response at line {}, column {}",
                error.line(),
                error.column()
            )
        })?;
        match response.result {
            Some(result) if response.ok => Ok(result),
            _ => Err(format!(
                "Telegram {endpoint} failed (API code {:?})",
                response.error_code
            )
            .into()),
        }
    }

    fn download(&self, file_id: &str) -> Result<Audio> {
        #[derive(Deserialize)]
        struct TelegramFile {
            file_path: String,
        }

        let file: TelegramFile = self.request(
            "getFile",
            &[
                "--get".into(),
                "--data-urlencode".into(),
                format!("file_id={file_id}"),
            ],
        )?;
        if !file.file_path.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && segment
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        }) {
            return Err("invalid Telegram download path".into());
        }
        let url = format!(
            "https://api.telegram.org/file/bot{}/{}",
            self.token, file.file_path
        );
        let bytes = curl(
            "Telegram audio download",
            &url,
            &["--fail".into(), "--max-filesize".into(), "20000000".into()],
        )?;
        Ok(Audio { bytes })
    }

    fn delivery(&self, update: Update) -> Result<Delivery> {
        let next_offset = update
            .update_id
            .checked_add(1)
            .ok_or("invalid Telegram update ID")?;
        let mut delivery = Delivery {
            cursor: Cursor(next_offset.to_string()),
            created_at: 0,
            messages: Vec::new(),
        };
        let Some(message) = update
            .message
            .filter(|message| message.chat.id == self.chat_id)
        else {
            return Ok(delivery);
        };
        delivery.created_at = message.date;
        if let Some(text) = message.text {
            delivery
                .messages
                .push(Message::Text(Text { content: text }));
        }
        if let Some(audio) = message.voice.or(message.audio) {
            let audio = self.download(&audio.file_id).map_err(|error| {
                format!(
                    "could not download Telegram update {}: {error}",
                    update.update_id
                )
            })?;
            delivery.messages.push(Message::Audio(audio));
        }
        Ok(delivery)
    }
}

impl Poll for Telegram {
    fn source(&self) -> &Source {
        &self.source
    }

    fn poll<'a>(
        &'a self,
        after: Option<&Cursor>,
    ) -> Result<impl Iterator<Item = Result<Delivery>> + 'a + use<'a>> {
        let offset = after.map(|cursor| cursor.0.parse::<i64>()).transpose()?;
        let mut query = vec![
            "--get".into(),
            "--data-urlencode".into(),
            "allowed_updates=[\"message\"]".into(),
            "--data-urlencode".into(),
            "limit=100".into(),
            "--data-urlencode".into(),
            "timeout=0".into(),
        ];
        if let Some(offset) = offset {
            query.extend(["--data-urlencode".into(), format!("offset={offset}")]);
        }
        tracing::debug!(offset, "Polling Telegram for pending updates");
        let mut updates: Vec<Update> = self.request("getUpdates", &query)?;
        let received = updates.len();
        updates.sort_by_key(|update| update.update_id);
        updates.dedup_by_key(|update| update.update_id);
        if updates.len() < received {
            tracing::warn!(
                duplicates = received - updates.len(),
                "Telegram returned duplicate updates in a batch",
            );
        }
        if updates
            .first()
            .is_some_and(|update| update.update_id < offset.unwrap_or(0))
        {
            return Err("Telegram returned an update before the requested offset".into());
        }
        Ok(updates.into_iter().map(|update| self.delivery(update)))
    }
}

/// Pass credentials through stdin so they stay out of process arguments and errors.
fn curl(operation: &str, url: &str, args: &[String]) -> Result<Vec<u8>> {
    let config = format!("url = {}\n", serde_json::to_string(url)?);
    let mut process = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    let mut child = process
        .args([
            "-q",
            "--silent",
            "--connect-timeout",
            "15",
            "--max-time",
            "180",
            "--config",
            "-",
        ])
        .args(args)
        .env_remove("TELEGRAM_BOT_TOKEN")
        .env_remove("OPENAI_API_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("could not launch curl for {operation}: {error}"))?;
    let write = child
        .stdin
        .take()
        .expect("piped curl input")
        .write_all(config.as_bytes());
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(format!("{operation} failed (curl {})", output.status).into());
    }
    write?;
    Ok(output.stdout)
}
