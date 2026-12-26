use super::*;

#[test]
fn a_project_file_says_what_is_known_in_its_files() {
    let dir = tempfile::tempdir().expect("dir");
    let project = dir.path().join("src/Shop/Shop.csproj");
    std::fs::create_dir_all(dir.path().join("src/Shop/Models")).expect("folder");
    let text = "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup>\
                <ImplicitUsings>enable</ImplicitUsings></PropertyGroup>\
                <ItemGroup><Using Include=\"Xunit\" /></ItemGroup></Project>";
    std::fs::write(&project, text).expect("written");
    let file = dir.path().join("src/Shop/Models/Order.cs");
    assert_eq!(
        nearest(dir.path(), &file).as_deref(),
        Some(project.as_path())
    );
    assert_eq!(nearest(dir.path(), &dir.path().join("a.cs")), None);
    let known = spaces(&project);
    assert!(known.contains(&"System.Linq".to_string()) && known.contains(&"Xunit".to_string()));
    std::fs::write(&project, "<Project />").expect("written");
    assert_eq!(spaces(&project), Vec::<String>::new());
    let shared = "<Project><ImplicitUsings>true</ImplicitUsings></Project>";
    std::fs::write(dir.path().join("Directory.Build.props"), shared).expect("written");
    assert_eq!(spaces(&project).len(), IMPLICIT.len());
}

#[test]
fn the_newest_framework_and_the_packages_restored_are_used() {
    let dir = tempfile::tempdir().expect("dir");
    let put = |path: &str, text: &str| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().expect("folder")).expect("folder");
        std::fs::write(&path, text).expect("written");
        path
    };
    put(
        "net/packs/Microsoft.NETCore.App.Ref/9.0.7/ref/net9.0/Old.dll",
        "",
    );
    let new = put(
        "net/packs/Microsoft.NETCore.App.Ref/10.0.1/ref/net10.0/New.dll",
        "",
    );
    let package = put("packages/xunit/2.9.0/lib/net8.0/xunit.dll", "");
    let assets = serde_json::json!({
        "packageFolders": { dir.path().join("packages").display().to_string(): {} },
        "libraries": { "xunit/2.9.0": { "type": "package", "path": "xunit/2.9.0" } },
        "targets": { "net9.0": {
            "xunit/2.9.0": { "type": "package", "compile": { "lib/net8.0/xunit.dll": {} } },
            "Shop/1.0.0": { "type": "project", "compile": { "bin/placeholder/Shop.dll": {} } },
        } },
    });
    put("Shop/obj/project.assets.json", &assets.to_string());
    let project = put("Shop/Shop.csproj", "<Project />");
    assert_eq!(
        assemblies(&dir.path().join("net"), Some(&project)),
        [new, package]
    );
}
