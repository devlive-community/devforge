use devforge_store::Store;

use crate::model::{Arch, Toolchain, ToolchainId, ToolchainKind, ToolchainSource, Version};
use crate::project::{PROJECT_FILE, bound, choose, chosen};
use crate::registry::Registry;

struct Fixture {
    temp: tempfile::TempDir,
    registry: Registry,
    kind: ToolchainKind,
}

impl Fixture {
    fn new() -> Self {
        Self {
            temp: tempfile::tempdir().expect("temp"),
            registry: Registry::new(Store::in_memory().expect("store")).expect("registry"),
            kind: ToolchainKind::new("python").expect("kind"),
        }
    }

    fn add(&self, folder: &str, version: &str) -> ToolchainId {
        let home = self.temp.path().join("sdks").join(folder);
        std::fs::create_dir_all(&home).expect("home");
        let version = Version::parse(version).expect("version");
        let source = ToolchainSource::Manual;
        let kind = self.kind.clone();
        let toolchain = Toolchain::new(kind, None, version, Arch::host(), home, source);
        self.registry.add(toolchain).expect("add").id
    }

    fn file(&self) -> Option<String> {
        std::fs::read_to_string(self.temp.path().join(PROJECT_FILE)).ok()
    }

    fn write(&self, text: &str) {
        let path = self.temp.path().join(PROJECT_FILE);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        std::fs::write(path, text).expect("write");
    }

    fn choose(&self, id: Option<&ToolchainId>) -> devforge_base::Result<()> {
        choose(&self.registry, self.temp.path(), &self.kind, id)
    }

    fn uses(&self) -> [Option<ToolchainId>; 2] {
        let project = self.temp.path().display().to_string();
        let chosen = chosen(&self.registry, &project, &self.kind).expect("chosen");
        let bound = bound(&self.registry, &project, &self.kind).expect("bound");
        [chosen.map(|t| t.id), bound.map(|t| t.id)]
    }
}

#[test]
fn a_choice_is_kept_in_the_project() {
    let f = Fixture::new();
    let old = f.add("old", "3.11.2+4");
    let same = f.add("same", "3.11.2");
    f.choose(Some(&old)).expect("choose");
    assert_eq!(
        f.file().as_deref(),
        Some("[python]\nversion = \"3.11.2\"\n")
    );
    assert_eq!(f.uses(), [Some(old.clone()), Some(old)], "not {same}");
    f.choose(None).expect("back");
    assert_eq!(f.file(), None, "nothing is left of it");
    assert_eq!(f.uses(), [None, None]);
}

#[test]
fn the_rest_of_the_file_stays_as_it_was() {
    let f = Fixture::new();
    let id = f.add("new", "3.13.0");
    let ours = "# ours\n[jdk]\nversion = \"21\" # for the build\n";
    f.write(ours);
    f.choose(Some(&id)).expect("choose");
    let text = f.file().expect("file");
    assert!(text.starts_with(ours) && text.contains("[python]\nversion = \"3.13.0\""));
    f.choose(None).expect("back");
    assert_eq!(f.file().as_deref(), Some(ours));

    f.write("[jdk");
    let error = f.choose(Some(&id)).expect_err("not read");
    assert_eq!(error.code(), "toolchains.project-file-invalid");
    assert_eq!(f.file().as_deref(), Some("[jdk"));
}

#[test]
fn what_the_file_says_since_counts_more() {
    let f = Fixture::new();
    let (old, new) = (f.add("old", "3.11.2"), f.add("new", "3.13.0"));
    f.choose(Some(&old)).expect("choose");
    f.write("[python]\nversion = \"3.13\"\n");
    assert_eq!(f.uses(), [None, Some(new)]);
    f.write("[python]\nversion = \"3.9\"\n");
    assert_eq!(f.uses(), [None, None], "none is there");
}

#[test]
fn a_choice_follows_an_upgrade_in_its_folder() {
    let f = Fixture::new();
    let old = f.add("python", "3.12.1");
    f.choose(Some(&old)).expect("choose");
    let new = f.add("python", "3.12.2");
    assert_eq!(f.uses(), [Some(new.clone()), Some(new)]);
}
