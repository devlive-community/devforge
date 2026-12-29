use devforge_base::PluginId;
use serde_json::json;

use super::*;

#[test]
fn the_users_path_may_name_the_program_or_its_folder() {
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = SettingsService::new(&platform, None).expect("settings");
    let codex = &PROGRAMS[1];
    let temp = tempfile::tempdir().expect("temp");
    let file = temp
        .path()
        .join(if cfg!(windows) { "codex.cmd" } else { "codex" });
    assert_eq!(codex.asked(&settings), None);
    settings
        .set(codex.setting, json!(temp.path()))
        .expect("set");
    assert_eq!(codex.file(&settings), None, "nothing else is run instead");
    std::fs::write(&file, "").expect("write");
    assert_eq!(codex.file(&settings), Some(file.clone()));
    settings.set(codex.setting, json!(file)).expect("set");
    assert_eq!(codex.file(&settings), Some(file));
}
