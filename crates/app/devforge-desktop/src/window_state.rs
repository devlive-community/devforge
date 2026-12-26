//! Where windows were, and which projects were open, kept in the application database so the
//! next start looks the way the last session ended.
//!
//! Sizes and positions are logical pixels. A window's place is followed in memory while it
//! moves and written on [`WindowStates::flush`], so dragging a window never writes to disk.
//! A saved place that no screen shows any more (a monitor was unplugged) keeps its size and
//! the window is centered instead.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use devforge_base::Result;
use devforge_store::rusqlite::params;
use devforge_store::{Migration, Store, sql_error};

use crate::sessions::lock;

const NAMESPACE: &str = "window-state";

const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: "CREATE TABLE window_states (
              key       TEXT PRIMARY KEY NOT NULL,
              x         REAL NOT NULL,
              y         REAL NOT NULL,
              width     REAL NOT NULL,
              height    REAL NOT NULL,
              maximized INTEGER NOT NULL DEFAULT 0
          );
          CREATE TABLE open_projects (
              path     TEXT PRIMARY KEY NOT NULL,
              position INTEGER NOT NULL
          );",
    },
    Migration {
        version: 2,
        sql: "ALTER TABLE open_projects ADD COLUMN main INTEGER NOT NULL DEFAULT 1;",
    },
];

/// How much of a window's top edge a screen must show for the saved place to be used: enough
/// to grab the title bar.
const VISIBLE_WIDTH: f64 = 120.0;
const VISIBLE_HEIGHT: f64 = 32.0;

/// A window's place, in logical pixels: its outer position and inner size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// Whether it was maximized; the other fields are its place when it is not.
    pub maximized: bool,
}

/// A screen's work area, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Where a new window goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub width: f64,
    pub height: f64,
    /// `None` centers the window.
    pub position: Option<(f64, f64)>,
    pub maximized: bool,
}

impl Placement {
    /// Where a window of `size` (at least `min`) goes, given its saved place and the screens.
    pub fn of(saved: Option<&Bounds>, areas: &[Area], size: (f64, f64), min: (f64, f64)) -> Self {
        let Some(saved) = saved.filter(|b| b.width.is_finite() && b.height.is_finite()) else {
            return Self {
                width: size.0,
                height: size.1,
                position: None,
                maximized: false,
            };
        };
        let screen = areas.iter().find(|area| shows_title_bar(area, saved));
        // Never larger than the biggest screen, so a window from a larger monitor still fits.
        let (max_width, max_height) = areas.iter().fold((0.0_f64, 0.0_f64), |(w, h), area| {
            (w.max(area.width), h.max(area.height))
        });
        let fit = |value: f64, min: f64, max: f64| {
            let value = if max > 0.0 { value.min(max) } else { value };
            value.max(min)
        };
        Self {
            width: fit(saved.width, min.0, max_width),
            height: fit(saved.height, min.1, max_height),
            position: screen.map(|_| (saved.x, saved.y)),
            maximized: saved.maximized,
        }
    }
}

fn shows_title_bar(area: &Area, bounds: &Bounds) -> bool {
    let left = bounds.x.max(area.x);
    let right = (bounds.x + bounds.width).min(area.x + area.width);
    let top = bounds.y.max(area.y);
    let bottom = (bounds.y + VISIBLE_HEIGHT).min(area.y + area.height);
    right - left >= VISIBLE_WIDTH.min(bounds.width) && bottom - top >= VISIBLE_HEIGHT
}

/// The key of the welcome window's place.
pub const WELCOME_KEY: &str = "welcome";

/// The key of the place of a project's window.
pub fn project_key(path: &str) -> String {
    format!("project:{path}")
}

#[derive(Debug)]
pub struct WindowStates {
    store: Arc<Store>,
    /// Places changed since the last flush.
    changed: Mutex<HashMap<String, Bounds>>,
}

impl WindowStates {
    pub fn new(store: Arc<Store>) -> Result<Self> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        Ok(Self {
            store,
            changed: Mutex::new(HashMap::new()),
        })
    }

    /// The last place of the window `key`.
    pub fn get(&self, key: &str) -> Option<Bounds> {
        if let Some(bounds) = lock(&self.changed).get(key) {
            return Some(*bounds);
        }
        let found = self.store.with(|db| {
            let mut statement = db
                .prepare("SELECT x, y, width, height, maximized FROM window_states WHERE key = ?1")
                .map_err(|e| sql_error(&e))?;
            let mut rows = statement
                .query_map(params![key], |row| {
                    Ok(Bounds {
                        x: row.get(0)?,
                        y: row.get(1)?,
                        width: row.get(2)?,
                        height: row.get(3)?,
                        maximized: row.get(4)?,
                    })
                })
                .map_err(|e| sql_error(&e))?;
            rows.next().transpose().map_err(|e| sql_error(&e))
        });
        found.unwrap_or_else(|error| {
            tracing::warn!(code = error.code(), %error, "a window place is unreadable");
            None
        })
    }

    /// Follows the window `key` to `bounds`, written on the next flush.
    pub fn track(&self, key: &str, bounds: Bounds) {
        lock(&self.changed).insert(key.to_string(), bounds);
    }

    /// Follows a change of the window `key` being maximized, keeping its place.
    pub fn track_maximized(&self, key: &str, maximized: bool) {
        if let Some(mut bounds) = self.get(key) {
            bounds.maximized = maximized;
            self.track(key, bounds);
        }
    }

    /// Writes the places that changed.
    pub fn flush(&self) -> Result<()> {
        let changed: Vec<_> = lock(&self.changed).drain().collect();
        if changed.is_empty() {
            return Ok(());
        }
        self.store.transaction(|tx| {
            for (key, b) in &changed {
                tx.execute(
                    "INSERT INTO window_states (key, x, y, width, height, maximized)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT(key) DO UPDATE SET x = ?2, y = ?3, width = ?4, height = ?5,
                         maximized = ?6",
                    params![key, b.x, b.y, b.width, b.height, b.maximized],
                )
                .map_err(|e| sql_error(&e))?;
            }
            Ok(())
        })
    }

    /// The projects in each window open when the application last quit, in the order they were
    /// opened; the first of a window is the one it was opened for.
    pub fn open_windows(&self) -> Vec<Vec<String>> {
        let found = self.store.with(|db| {
            let mut statement = db
                .prepare("SELECT path, main FROM open_projects ORDER BY position")
                .map_err(|e| sql_error(&e))?;
            let rows = statement
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
                })
                .map_err(|e| sql_error(&e))?;
            rows.collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|e| sql_error(&e))
        });
        let found = found.unwrap_or_else(|error| {
            tracing::warn!(code = error.code(), %error, "the open projects are unreadable");
            Vec::new()
        });
        let mut windows: Vec<Vec<String>> = Vec::new();
        for (path, main) in found {
            match windows.last_mut() {
                Some(window) if !main => window.push(path),
                _ => windows.push(vec![path]),
            }
        }
        windows
    }

    /// Remembers the projects in each window open now.
    pub fn set_open_windows(&self, windows: &[Vec<String>]) -> Result<()> {
        let paths = windows
            .iter()
            .flat_map(|window| window.iter().enumerate().map(|(at, path)| (path, at == 0)));
        self.store.transaction(|tx| {
            tx.execute("DELETE FROM open_projects", [])
                .map_err(|e| sql_error(&e))?;
            for (position, (path, main)) in paths.enumerate() {
                tx.execute(
                    "INSERT OR IGNORE INTO open_projects (path, position, main) VALUES (?1, ?2, ?3)",
                    params![path, i64::try_from(position).unwrap_or(i64::MAX), main],
                )
                .map_err(|e| sql_error(&e))?;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
#[path = "window_state_test.rs"]
mod tests;
