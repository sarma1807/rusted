//! Every adjustable default (times, sizes, limits) lives here and nowhere else.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Version of the on-disk settings format. Increase it on incompatible changes.
pub const FORMAT_VERSION: u32 = 1;

/// Screens with more pixels than this are drawn by the graphics card.
pub const CPU_DRAWING_MAX_PIXELS: u64 = 2560 * 1600;

/// Larger Markdown and HTML files are only shown as text.
pub const PREVIEW_MAX_BYTES: u64 = 2 * MIB;

/// Larger files are not compared.
pub const COMPARE_MAX_BYTES: u64 = 10 * MIB;

/// Files shown side by side in split view.
pub const SPLIT_MAX_COLUMNS: usize = 3;

const MIB: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    FollowSystem,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,

    /// Seconds between timed auto-saves.
    pub autosave_interval_secs: u32,
    pub autosave_on_timer: bool,
    pub autosave_on_focus_loss: bool,
    /// Above this size, auto-save writes a recovery file instead of the real file.
    pub autosave_max_file_bytes: u64,
    /// Folders and file name patterns that are never auto-saved.
    pub autosave_exclude: Vec<String>,

    /// How long backups made before the first auto-save are kept.
    pub backup_keep_days: u32,
    pub backup_max_total_bytes: u64,

    /// Files up to this size are loaded fully into memory.
    pub in_memory_max_bytes: u64,
    /// Limit for the block cache used by larger files.
    pub block_cache_bytes: u64,

    pub tab_width: u8,
    pub insert_spaces: bool,
    pub word_wrap: bool,
    pub line_numbers: bool,
    /// Marks spaces, tabs, line ends and characters that cannot be seen.
    pub show_hidden: bool,
    pub highlight_current_line: bool,
    pub font: String,
    /// Font size change from zooming, in points.
    pub zoom: i32,
    pub restore_session: bool,
    /// Shows the About window for a moment when the app starts.
    pub about_at_start: bool,

    /// Shortcuts that differ from the defaults, by command id. An empty list
    /// removes the shortcut.
    pub shortcuts: BTreeMap<String, Vec<String>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            autosave_interval_secs: 60,
            autosave_on_timer: true,
            autosave_on_focus_loss: true,
            autosave_max_file_bytes: 100 * MIB,
            autosave_exclude: Vec::new(),
            backup_keep_days: 7,
            backup_max_total_bytes: 500 * MIB,
            in_memory_max_bytes: 64 * MIB,
            block_cache_bytes: 32 * MIB,
            tab_width: 4,
            insert_spaces: true,
            word_wrap: false,
            line_numbers: true,
            show_hidden: false,
            highlight_current_line: true,
            font: "Red Hat Mono 14".into(),
            zoom: 0,
            restore_session: true,
            about_at_start: true,
            shortcuts: BTreeMap::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_plan() {
        let s = Settings::default();
        assert_eq!(s.autosave_interval_secs, 60);
        assert!(s.autosave_on_timer && s.autosave_on_focus_loss);
        assert_eq!(s.autosave_max_file_bytes, 104_857_600);
        assert_eq!(s.in_memory_max_bytes, 67_108_864);
        assert_eq!(s.backup_keep_days, 7);
        assert_eq!(s.theme, Theme::Dark);
        assert_eq!(s.font, "Red Hat Mono 14");
    }
}
