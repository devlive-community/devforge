use super::*;

const LUA: Managed = Managed {
    brew: &["lua", "lua@5.4", "luajit"],
    brew_with: &["luarocks"],
    winget: &[("DEVCOM.Lua", "5.4")],
    apt: &["lua5.4", "luarocks"],
    dnf: &["lua"],
    pacman: &["lua"],
};

#[test]
fn homebrew_offers_what_is_not_there() {
    let info = json!({ "formulae": [
        { "name": "luajit", "versions": { "stable": "2.1" }, "installed": [], "disabled": true },
        { "name": "lua@5.4", "versions": { "stable": "5.4.9" }, "installed": [], "disabled": false },
        { "name": "lua", "versions": { "stable": "5.5.1" }, "installed": [{}], "disabled": false },
    ] });
    assert_eq!(
        LUA.formulas(&info),
        [("lua@5.4".to_string(), "5.4.9".to_string())]
    );
}

#[test]
fn each_manager_is_told_what_to_install() {
    let run = |manager: Manager, id: &str| LUA.of(&manager, "resolve", &json!({ "id": id }));
    let brew = run(Manager::Brew("/b/brew".into()), "lua@5.4").expect("brew");
    let wanted = json!({ "program": "/b/brew",
        "args": ["install", "--formula", "lua@5.4", "luarocks"],
        "env": { "HOMEBREW_NO_AUTO_UPDATE": "1", "HOMEBREW_NO_INSTALL_UPGRADE": "1" } });
    assert_eq!(brew["run"], wanted);
    let apt = run(Manager::Linux("/usr/bin/apt-get"), "lua5.4 luarocks").expect("apt");
    let wanted = json!({ "program": "/usr/bin/pkexec",
        "args": ["/usr/bin/apt-get", "install", "-y", "lua5.4", "luarocks"], "env": {} });
    assert_eq!(apt["run"], wanted);
    let unknown = run(Manager::Winget, "Other.Thing").expect_err("unknown");
    assert_eq!(unknown.code(), "toolchain.package-unknown");
}

#[test]
fn packages_are_those_of_the_version_asked_for() {
    let list = |version: &str| {
        let query = json!({ "version": version });
        let answer = LUA
            .of(&Manager::Winget, "listRemote", &query)
            .expect("list");
        answer["packages"].as_array().map_or(0, Vec::len)
    };
    assert_eq!(
        (list("5"), list("5.4"), list("5.3"), list("")),
        (1, 1, 0, 1)
    );
}
