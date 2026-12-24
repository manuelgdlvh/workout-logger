use std::{
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use crate::{
    Result,
    message::{Audio, Text},
};

use super::Transcribe;

pub(crate) struct FasterWhisper {
    pub python: Option<PathBuf>,
    pub model: PathBuf,
}

impl Transcribe for FasterWhisper {
    fn transcribe(&self, audio: Vec<Audio>) -> Result<Vec<Text>> {
        audio
            .into_iter()
            .map(|audio| self.recording(audio))
            .collect()
    }
}

impl FasterWhisper {
    fn recording(&self, audio: Audio) -> Result<Text> {
        let model = &self.model;
        if !model.join("model.bin").is_file() {
            return Err(format!("Faster-Whisper model missing at {}", model.display()).into());
        }
        if let Some(python) = &self.python
            && !python.is_file()
        {
            return Err(format!(
                "faster-whisper.python_bin does not point to a Python executable: {}",
                python.display()
            )
            .into());
        }
        let python = self
            .python
            .as_deref()
            .unwrap_or_else(|| Path::new("python"));
        let mut child = Command::new(python)
            .arg("-c")
            .arg(include_str!("transcribe.py"))
            .arg(model)
            .env("HF_HUB_OFFLINE", "1")
            .env_remove("TELEGRAM_BOT_TOKEN")
            .env_remove("OPENAI_API_KEY")
            .env_remove("CODEX_API_KEY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("could not launch Python for Faster-Whisper: {error}"))?;

        let mut stdin = child.stdin.take().expect("piped Faster-Whisper input");
        let stdout = child.stdout.take().expect("piped Faster-Whisper output");
        let stderr = child.stderr.take().expect("piped Faster-Whisper errors");
        thread::scope(|scope| {
            // Feed audio and drain both output pipes while the timeout is active.
            let stdin = scope.spawn(move || stdin.write_all(&audio.bytes));
            let stdout = scope.spawn(|| read_pipe(stdout));
            let stderr = scope.spawn(|| read_pipe(stderr));
            let start = Instant::now();
            let status = loop {
                match child.try_wait() {
                    Ok(Some(status)) => break status,
                    Ok(None) if start.elapsed() < Duration::from_secs(600) => {
                        thread::sleep(Duration::from_millis(100));
                    }
                    result => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(match result {
                            Err(error) => format!("could not wait for Faster-Whisper: {error}"),
                            Ok(_) => "Faster-Whisper timed out".into(),
                        }
                        .into());
                    }
                }
            };
            let stdout = stdout.join().expect("Faster-Whisper stdout reader")?;
            let stderr = stderr.join().expect("Faster-Whisper stderr reader")?;
            if !status.success() {
                return Err(format!(
                    "Faster-Whisper failed ({status}): {}",
                    String::from_utf8_lossy(&stderr).trim()
                )
                .into());
            }
            stdin.join().expect("Faster-Whisper stdin writer")?;
            let content = String::from_utf8(stdout)
                .map_err(|error| format!("Faster-Whisper returned invalid UTF-8: {error}"))?;
            Ok(Text { content })
        })
    }
}

fn read_pipe(mut pipe: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    pipe.read_to_end(&mut bytes)?;
    Ok(bytes)
}
