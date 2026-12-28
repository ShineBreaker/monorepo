//! 持久化少量与配置无关的界面提示状态。

use crate::security;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const STATE_FILE: &str = "ui-state";

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct UiState {
    pub widget_hint_shown: bool,
}

fn state_path() -> Result<PathBuf, String> {
    security::config_dir()
        .map(|directory| directory.join(STATE_FILE))
        .map_err(|error| error.to_string())
}

pub fn load_state() -> UiState {
    let Ok(path) = state_path() else {
        return UiState::default();
    };
    load_state_from(&path)
}

pub fn load_state_from(path: &Path) -> UiState {
    let Ok(contents) = fs::read_to_string(path) else {
        return UiState::default();
    };
    toml::from_str(&contents).unwrap_or_else(|error| {
        log::warn!("ui state {} is unreadable: {error}", path.display());
        UiState::default()
    })
}

pub fn save_state(state: &UiState) -> Result<(), String> {
    let path = state_path()?;
    save_state_to(&path, state)
}

pub fn save_state_to(path: &Path, state: &UiState) -> Result<(), String> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|error| format!("无法创建配置目录 {}：{error}", parent.display()))?;
    let document =
        toml::to_string(state).map_err(|error| format!("无法序列化界面状态：{error}"))?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let temporary = path.with_extension(format!("tmp-{}-{nanos}", std::process::id()));
    let written = fs::write(&temporary, document)
        .map_err(|error| format!("无法写入 {}：{error}", temporary.display()))
        .and_then(|()| {
            fs::rename(&temporary, path)
                .map_err(|error| format!("无法替换 {}：{error}", path.display()))
        });
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

    fn temp_file() -> PathBuf {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "bot-glance-ui-state-{}-{id}/ui-state",
            std::process::id()
        ))
    }

    #[test]
    fn missing_and_invalid_state_use_defaults() {
        let path = temp_file();
        assert_eq!(load_state_from(&path), UiState::default());
        fs::create_dir_all(path.parent().expect("temporary parent")).expect("create parent");
        fs::write(&path, "widget_hint_shown = [").expect("write malformed state");
        assert_eq!(load_state_from(&path), UiState::default());
        fs::remove_dir_all(path.parent().expect("temporary parent")).expect("remove parent");
    }

    #[test]
    fn state_roundtrips_through_atomic_file_write() {
        let path = temp_file();
        let state = UiState {
            widget_hint_shown: true,
        };
        save_state_to(&path, &state).expect("save state");
        assert_eq!(load_state_from(&path), state);
        fs::remove_dir_all(path.parent().expect("temporary parent")).expect("remove parent");
    }
}
