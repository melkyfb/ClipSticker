//! Configuração TOML em XDG_CONFIG_HOME/clipsticker/config.toml (Apêndice B).

use crate::error::ConfigError;
use crate::types::{AnchorMode, PasteMode, Theme, UnknownSourcePolicy};
use serde::Deserialize;
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    pub history: HistoryConfig,
    pub ui: UiConfig,
    pub shortcut: ShortcutConfig,
    pub paste: PasteConfig,
    pub privacy: PrivacyConfig,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HistoryConfig {
    pub max_recent: usize,
    pub max_text_bytes: usize,
    pub max_png_bytes: usize,
    pub max_pixels: u64,
}

impl Default for HistoryConfig {
    fn default() -> Self {
        Self {
            max_recent: 30,
            max_text_bytes: 1_048_576,
            max_png_bytes: 10_485_760,
            max_pixels: 16_000_000,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct UiConfig {
    pub theme: Theme,
    pub anchor: AnchorMode,
    pub offset_y: u32,
    pub margin: u32,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            anchor: AnchorMode::Auto,
            offset_y: 24,
            margin: 12,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ShortcutConfig {
    pub provider: String,
    pub binding: String,
}

impl Default for ShortcutConfig {
    fn default() -> Self {
        Self {
            provider: "desktop".into(),
            binding: "Super+V".into(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PasteConfig {
    pub mode: PasteMode,
    pub terminal_binding: String,
}

impl Default for PasteConfig {
    fn default() -> Self {
        Self {
            mode: PasteMode::Copy,
            terminal_binding: "Ctrl+Shift+V".into(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PrivacyConfig {
    pub ignored_app_ids: Vec<String>,
    pub unknown_source: UnknownSourcePolicy,
}

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            ignored_app_ids: Vec::new(),
            unknown_source: UnknownSourcePolicy::SkipIfFiltered,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            history: HistoryConfig::default(),
            ui: UiConfig::default(),
            shortcut: ShortcutConfig::default(),
            paste: PasteConfig::default(),
            privacy: PrivacyConfig::default(),
        }
    }
}

pub fn default_config() -> Config {
    Config::default()
}

pub fn load_config(path: &Path) -> Result<Config, ConfigError> {
    if !path.exists() {
        return Ok(Config::default());
    }
    let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    parse_config(&text)
}

pub fn parse_config(text: &str) -> Result<Config, ConfigError> {
    let value: toml::Value =
        toml::from_str(text).map_err(|e| ConfigError::InvalidToml(e.to_string()))?;
    let table = value
        .as_table()
        .ok_or_else(|| ConfigError::InvalidToml("raiz deve ser uma tabela".into()))?;

    let allowed_sections = ["history", "ui", "shortcut", "paste", "privacy"];
    for key in table.keys() {
        if !allowed_sections.contains(&key.as_str()) {
            return Err(ConfigError::InvalidKey {
                key: key.clone(),
                reason: "seção desconhecida".into(),
            });
        }
    }

    let empty = toml::map::Map::new();
    let section = |name: &str| -> Result<&toml::map::Map<String, toml::Value>, ConfigError> {
        match table.get(name) {
            None => Ok(&empty),
            Some(toml::Value::Table(t)) => Ok(t),
            Some(_) => Err(ConfigError::InvalidKey {
                key: name.into(),
                reason: "esperada uma tabela".into(),
            }),
        }
    };

    // Validação explícita por chave para que erros de privacidade nunca sejam
    // ignorados silenciosamente (RFC §07).
    let allowed: [(&str, &[&str]); 5] = [
        ("history", &["max_recent", "max_text_bytes", "max_png_bytes", "max_pixels"]),
        ("ui", &["theme", "anchor", "offset_y", "margin"]),
        ("shortcut", &["provider", "binding"]),
        ("paste", &["mode", "terminal_binding"]),
        ("privacy", &["ignored_app_ids", "unknown_source"]),
    ];
    for (name, keys) in allowed {
        for key in section(name)?.keys() {
            if !keys.contains(&key.as_str()) {
                return Err(ConfigError::InvalidKey {
                    key: format!("{name}.{key}"),
                    reason: "chave desconhecida".into(),
                });
            }
        }
    }

    let history = section("history")?;
    check_positive_usize(history, "history", "max_recent")?;
    check_positive_usize(history, "history", "max_text_bytes")?;
    check_positive_usize(history, "history", "max_png_bytes")?;
    check_positive_u64(history, "history", "max_pixels")?;

    let ui = section("ui")?;
    check_enum(ui, "ui", "theme", &["system", "light", "dark"])?;
    check_enum(ui, "ui", "anchor", &["auto", "caret", "pointer", "center"])?;
    check_positive_u64(ui, "ui", "offset_y")?;
    check_positive_u64(ui, "ui", "margin")?;

    let shortcut = section("shortcut")?;
    check_string(shortcut, "shortcut", "provider")?;
    check_string(shortcut, "shortcut", "binding")?;

    let paste = section("paste")?;
    check_enum(paste, "paste", "mode", &["copy", "auto"])?;
    check_string(paste, "paste", "terminal_binding")?;

    let privacy = section("privacy")?;
    check_enum(
        privacy,
        "privacy",
        "unknown_source",
        &["skip", "skip_if_filtered", "allow"],
    )?;
    if let Some(v) = privacy.get("ignored_app_ids") {
        let arr = v.as_array().ok_or_else(|| ConfigError::InvalidKey {
            key: "privacy.ignored_app_ids".into(),
            reason: "esperada uma lista de strings".into(),
        })?;
        if arr.iter().any(|e| e.as_str().is_none()) {
            return Err(ConfigError::InvalidKey {
                key: "privacy.ignored_app_ids".into(),
                reason: "esperada uma lista de strings".into(),
            });
        }
    }

    let cfg: Config = toml::from_str(text)
        .map_err(|e| ConfigError::InvalidToml(e.to_string()))?;
    Ok(cfg)
}

fn full_key(section: &str, key: &str) -> String {
    format!("{section}.{key}")
}

fn check_enum(
    table: &toml::map::Map<String, toml::Value>,
    section: &str,
    key: &str,
    allowed: &[&str],
) -> Result<(), ConfigError> {
    if let Some(v) = table.get(key) {
        let s = v.as_str().ok_or_else(|| ConfigError::InvalidKey {
            key: full_key(section, key),
            reason: "esperada uma string".into(),
        })?;
        if !allowed.contains(&s) {
            return Err(ConfigError::InvalidKey {
                key: full_key(section, key),
                reason: format!("valor '{s}' não permitido (use: {})", allowed.join(", ")),
            });
        }
    }
    Ok(())
}

fn check_string(
    table: &toml::map::Map<String, toml::Value>,
    section: &str,
    key: &str,
) -> Result<(), ConfigError> {
    if let Some(v) = table.get(key) {
        if v.as_str().is_none() {
            return Err(ConfigError::InvalidKey {
                key: full_key(section, key),
                reason: "esperada uma string".into(),
            });
        }
    }
    Ok(())
}

fn check_positive_usize(
    table: &toml::map::Map<String, toml::Value>,
    section: &str,
    key: &str,
) -> Result<(), ConfigError> {
    match table.get(key).and_then(|v| v.as_integer()) {
        None if table.contains_key(key) => Err(ConfigError::InvalidKey {
            key: full_key(section, key),
            reason: "esperado um inteiro".into(),
        }),
        Some(n) if n < 1 => Err(ConfigError::InvalidKey {
            key: full_key(section, key),
            reason: "deve ser >= 1".into(),
        }),
        Some(n) if usize::try_from(n).is_err() => Err(ConfigError::InvalidKey {
            key: full_key(section, key),
            reason: "inteiro fora do intervalo".into(),
        }),
        _ => Ok(()),
    }
}

fn check_positive_u64(
    table: &toml::map::Map<String, toml::Value>,
    section: &str,
    key: &str,
) -> Result<(), ConfigError> {
    match table.get(key).and_then(|v| v.as_integer()) {
        None if table.contains_key(key) => Err(ConfigError::InvalidKey {
            key: full_key(section, key),
            reason: "esperado um inteiro não negativo".into(),
        }),
        Some(n) if n < 0 => Err(ConfigError::InvalidKey {
            key: full_key(section, key),
            reason: "deve ser >= 0".into(),
        }),
        _ => Ok(()),
    }
}

/// Conjunto de app IDs ignorados para checagem O(1) na política de captura.
pub fn ignored_app_ids(config: &Config) -> HashSet<&str> {
    config.privacy.ignored_app_ids.iter().map(String::as_str).collect()
}
