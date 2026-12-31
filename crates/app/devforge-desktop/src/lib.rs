//! The DevForge desktop shell: Tauri windows around the web front end, a welcome window while
//! no project is open and one window per project. The shell owns the windows and their chrome
//! only; everything the IDE does reaches the core through the DevForge
//! Protocol.

// The schema of the AI settings is one large `json!`.
#![recursion_limit = "256"]

mod accounts;
mod acp;
mod ai_acp;
mod ai_acp_told;
mod ai_agent;
mod ai_agent_changes;
mod ai_background;
#[cfg(unix)]
pub mod ai_bridge;
mod ai_chat;
mod ai_claude;
mod ai_code_fixes;
mod ai_code_reach;
mod ai_code_tools;
mod ai_codex;
pub mod ai_command;
#[cfg(windows)]
pub mod ai_confined;
mod ai_context;
mod ai_debug;
mod ai_edit;
mod ai_egress;
#[cfg(any(test, feature = "headless"))]
pub mod ai_eval;
mod ai_extras;
mod ai_folder;
mod ai_gateway;
mod ai_goal;
mod ai_history;
mod ai_hooks;
mod ai_ide_tools;
mod ai_installed;
mod ai_mcp;
mod ai_mcp_offers;
mod ai_meaning;
mod ai_pace;
mod ai_paths;
mod ai_personal;
mod ai_plugin_tools;
mod ai_providers;
mod ai_questions;
mod ai_rules;
mod ai_sandbox;
mod ai_seen;
mod ai_skills;
mod ai_spending;
mod ai_subagents;
mod ai_task_list;
mod ai_tools;
mod ai_view;
mod ai_view_steps;
mod ai_web;
mod annotations;
mod backends;
mod binary_files;
mod bridge;
mod capability_routes;
mod change_trackers;
mod code_blocks;
mod console_filters;
mod core;
mod coverage;
mod debugger;
mod declared_indexes;
mod decorations;
#[cfg(feature = "shell")]
mod desktop;
#[cfg(feature = "shell")]
mod desktop_notice;
mod documents;
mod download_consent;
mod downloads;
mod editor_keys;
mod env_files;
mod execution_targets;
mod executions;
mod file_checkers;
mod file_decorations;
mod file_editors;
mod file_formats;
mod file_operations;
mod file_styles;
mod file_systems;
mod file_templates;
mod file_texts;
mod file_types;
mod files;
mod find_history;
mod find_in_files;
mod folder_compare;
mod formatters;
mod full_names;
mod fuzzy;
mod generators;
mod grammars;
#[cfg(any(test, feature = "headless"))]
pub mod headless;
mod hot_exit;
mod i18n;
mod icon_themes;
mod indexing;
mod injection;
mod inline_completions;
mod inspection;
mod key_schemes;
mod keymaps;
mod language_servers;
mod language_services;
mod languages;
mod libraries;
mod licensing;
mod macros;
mod markers;
mod marketplace;
mod marketplace_service;
mod mcp;
mod mcp_oauth;
mod menus;
#[cfg(feature = "shell")]
mod native_menu;
mod new_projects;
mod onboarding;
mod own_files;
mod plugin_files;
mod plugin_network;
mod plugin_notices;
mod plugin_resources;
mod plugins;
mod project_scan;
mod project_watch;
mod projects;
mod quit;
mod recent;
mod refactorings;
pub mod remote;
mod run_addresses;
mod run_configurations;
mod run_history;
mod run_items;
mod run_order;
mod run_rules;
mod scratches;
mod search;
mod server_files;
mod server_works;
mod sessions;
mod setting_paths;
mod settings;
mod settings_sync;
mod shared_indexes;
mod startup;
mod structure;
mod stub_indexes;
mod symbols;
mod tasks;
mod telemetry;
mod templates;
mod test_events;
#[cfg(test)]
mod testing;
mod text_diff;
mod theme_import;
mod themes;
mod updater;
mod views;
mod visited;
#[cfg(feature = "shell")]
mod window;
mod window_projects;
#[cfg(feature = "shell")]
mod window_state;
mod workbench;
mod workspace;
mod zoom;

pub use bridge::{Bridge, Outbound, bulk_frame};
pub use core::{AppInfo, Core};
#[cfg(feature = "shell")]
pub use desktop::{run, run_with};
pub use i18n::{CHANGED, I18nState, LocaleInfo, PLATFORM, Translations, negotiate};
pub use licensing::{LicenseActivation, LicenseView, Licensing, Step};
pub use projects::RECENT_CHANGED;
pub use recent::RecentProject;
pub use startup::Folders;
#[cfg(feature = "shell")]
pub use window::{Boot, ThemePreference, View};
pub use workbench::{
    Alignment, Anchor, Layout, Panel, StatusBarWidget, ToolWindow, Workbench, WorkbenchState,
};
