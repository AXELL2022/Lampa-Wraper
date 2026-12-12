//! Размер, положение и развёрнутость окна (`window.json`).

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;

pub const MIN_WIDTH: i32 = 800;
pub const MIN_HEIGHT: i32 = 500;
const MAX_SIDE: i32 = 16384;
const MAX_COORD: i32 = 65536;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct WindowState {
    /// Нет на Wayland: там программа не управляет положением окна.
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub maximized: bool,
}

impl WindowState {
    fn sanitize(&mut self) {
        let in_range = |value: Option<i32>, min: i32, max: i32| {
            value.is_some_and(|value| (min..=max).contains(&value))
        };
        if !in_range(self.width, MIN_WIDTH, MAX_SIDE)
            || !in_range(self.height, MIN_HEIGHT, MAX_SIDE)
        {
            self.width = None;
            self.height = None;
        }
        if !in_range(self.x, -MAX_COORD, MAX_COORD) || !in_range(self.y, -MAX_COORD, MAX_COORD) {
            self.x = None;
            self.y = None;
        }
    }

    pub fn size(&self) -> Option<(i32, i32)> {
        Some((self.width?, self.height?))
    }
}

/// Нет файла или он испорчен — значения по умолчанию; ошибка чтения возвращается.
pub fn load(path: &Path) -> Result<WindowState, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(WindowState::default()),
        Err(err) => return Err(err.to_string()),
    };
    let mut state: WindowState = serde_json::from_slice(&bytes).unwrap_or_default();
    state.sanitize();
    Ok(state)
}

pub fn save_atomic(path: &Path, state: &WindowState) -> Result<(), String> {
    let parent = path.parent().ok_or("Не определён каталог настроек")?;
    std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    let mut state = state.clone();
    state.sanitize();
    let bytes = serde_json::to_vec_pretty(&state).map_err(|err| err.to_string())?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|err| err.to_string())?;
    file.write_all(&bytes).map_err(|err| err.to_string())?;
    file.as_file().sync_all().map_err(|err| err.to_string())?;
    file.persist(path).map_err(|err| err.error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(state: &WindowState) -> WindowState {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Папка с пробелом/window.json");
        save_atomic(&path, state).unwrap();
        load(&path).unwrap()
    }

    #[test]
    fn geometry_survives_a_restart() {
        let state = WindowState {
            x: Some(-1200),
            y: Some(40),
            width: Some(1400),
            height: Some(900),
            maximized: true,
        };
        assert_eq!(round_trip(&state), state);
    }

    #[test]
    fn too_small_window_is_dropped() {
        let loaded = round_trip(&WindowState {
            width: Some(100),
            height: Some(800),
            ..Default::default()
        });
        assert_eq!((loaded.width, loaded.height), (None, None));
    }

    #[test]
    fn absurd_position_is_dropped() {
        let loaded = round_trip(&WindowState {
            x: Some(10),
            y: Some(i32::MIN),
            ..Default::default()
        });
        assert_eq!((loaded.x, loaded.y), (None, None));
    }

    #[test]
    fn missing_or_corrupt_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("window.json");
        assert_eq!(load(&path).unwrap(), WindowState::default());
        std::fs::write(&path, "{broken").unwrap();
        assert_eq!(load(&path).unwrap(), WindowState::default());
    }
}
