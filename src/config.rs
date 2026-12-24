use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::Deserialize;
use tracing::level_filters::LevelFilter;

use crate::Result;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    pub(crate) hostname: Option<String>,
    #[serde(default = "default_data_dir")]
    pub(super) data_dir: PathBuf,
    #[serde(default = "default_log_level", deserialize_with = "parse_log_level")]
    pub(crate) log_level: LevelFilter,
    pub(super) telegram: TelegramConfig,
    pub(super) codex: CodexConfig,
    #[serde(default, rename = "faster-whisper")]
    pub(super) faster_whisper: FasterWhisperConfig,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TelegramConfig {
    pub bot_token: String,
    pub chat_id: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CodexConfig {
    pub bin: Option<PathBuf>,
    pub model: String,
    pub reasoning_effort: Option<String>,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct FasterWhisperConfig {
    pub python_bin: Option<PathBuf>,
    pub model_dir: PathBuf,
}

impl Default for FasterWhisperConfig {
    fn default() -> Self {
        Self {
            python_bin: None,
            model_dir: PathBuf::from("models/faster-whisper-small"),
        }
    }
}

impl Config {
    pub fn load(executable: &Path) -> Result<Self> {
        let directory = executable.parent().ok_or("missing executable directory")?;
        let path = directory.join("config.toml");
        let contents = fs::read_to_string(&path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        let mut config: Self = toml::from_str(&contents).map_err(|error| {
            let location = error.span().map_or_else(String::new, |span| {
                let line = contents
                    .as_bytes()
                    .iter()
                    .take(span.start)
                    .filter(|&&byte| byte == b'\n')
                    .count()
                    + 1;
                format!(" near line {line}")
            });
            format!(
                "invalid configuration in {}{location}; see config.example.toml",
                path.display()
            )
        })?;
        if let Some(hostname) = &mut config.hostname {
            hostname.make_ascii_lowercase();
            let valid = hostname.strip_suffix(".local").is_some_and(|label| {
                (1..=63).contains(&label.len())
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            });
            if !valid {
                return Err("hostname requires a name like workout.local".into());
            }
        }
        config.data_dir = directory.join(&config.data_dir);
        let codex = &mut config.codex;
        if codex.model.is_empty()
            || codex.model.starts_with('-')
            || codex.model.chars().any(char::is_whitespace)
        {
            return Err("codex.model must be a model ID".into());
        }
        if let Some(bin) = &mut codex.bin {
            *bin = directory.join(&bin);
        }
        let whisper = &mut config.faster_whisper;
        if let Some(python) = &mut whisper.python_bin {
            *python = directory.join(&python);
        }
        whisper.model_dir = directory.join(&whisper.model_dir);
        Ok(config)
    }
}

fn default_data_dir() -> PathBuf {
    PathBuf::from("data")
}

fn default_log_level() -> LevelFilter {
    LevelFilter::INFO
}

fn parse_log_level<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<LevelFilter, D::Error> {
    String::deserialize(deserializer)?
        .parse()
        .map_err(serde::de::Error::custom)
}

#[cfg(test)]
mod tests {
    use std::{env, time::SystemTime};

    use super::*;

    #[test]
    fn loads_file_and_resolves_paths_beside_executable() -> Result<()> {
        let unique = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_nanos();
        let directory =
            env::temp_dir().join(format!("workout-config-{}-{unique}", std::process::id()));
        fs::create_dir(&directory)?;
        let executable = directory.join("app.exe");
        let path = directory.join("config.toml");

        assert!(Config::load(&executable).is_err());
        fs::write(&path, "")?;
        assert!(Config::load(&executable).is_err());
        let telegram = "[telegram]\nbot_token = '123:test-token'\nchat_id = -100123\n";
        fs::write(&path, telegram)?;
        assert!(Config::load(&executable).is_err());
        fs::write(&path, format!("{telegram}[codex]\n"))?;
        assert!(Config::load(&executable).is_err());
        fs::write(&path, format!("{telegram}[codex]\nmodel = 'gpt-6-luna'\n"))?;
        let config = Config::load(&executable)?;
        assert_eq!(config.data_dir, directory.join("data"));
        assert_eq!(config.log_level, LevelFilter::INFO);
        assert!(config.codex.reasoning_effort.is_none());
        assert_eq!(
            config.faster_whisper.model_dir,
            directory.join("models/faster-whisper-small")
        );

        fs::write(
            &path,
            r#"
hostname = "Workout.local"
data_dir = "workouts"
log_level = "debug"
[telegram]
bot_token = "123:test-token"
chat_id = -100123
[codex]
bin = "tools/codex.exe"
model = "gpt-6-luna"
reasoning_effort = "low"
[faster-whisper]
python_bin = "tools/python.exe"
model_dir = "models/custom"
"#,
        )?;
        let config = Config::load(&executable)?;
        assert_eq!(config.hostname.as_deref(), Some("workout.local"));
        assert_eq!(config.data_dir, directory.join("workouts"));
        assert_eq!(config.log_level, LevelFilter::DEBUG);
        let telegram = config.telegram;
        assert_eq!(telegram.chat_id, -100123);
        assert_eq!(telegram.bot_token, "123:test-token");
        let codex = config.codex;
        assert_eq!(codex.bin, Some(directory.join("tools/codex.exe")));
        assert_eq!(codex.model, "gpt-6-luna");
        assert_eq!(codex.reasoning_effort.as_deref(), Some("low"));
        assert_eq!(
            config.faster_whisper.python_bin,
            Some(directory.join("tools/python.exe"))
        );
        assert_eq!(
            config.faster_whisper.model_dir,
            directory.join("models/custom")
        );

        fs::remove_file(path)?;
        fs::remove_dir(directory)?;
        Ok(())
    }
}
