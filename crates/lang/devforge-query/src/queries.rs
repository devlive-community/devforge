//! Queries of every language: where lines start in a file, which module a file belongs to and
//! what a module sees.

use std::collections::BTreeSet;
use std::sync::Arc;

use devforge_workspace::{DependencyTarget, SdkRef, SourceRoot};

use crate::Db;
use crate::inputs::{SourceFile, WorkspaceInput};

/// Where the lines of a text start, to turn byte offsets into lines and columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineIndex {
    starts: Vec<u32>,
    len: u32,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let mut starts = vec![0];
        for (at, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                starts.push(u32::try_from(at + 1).unwrap_or(u32::MAX));
            }
        }
        Self {
            starts,
            len: u32::try_from(text.len()).unwrap_or(u32::MAX),
        }
    }

    /// The number of lines (one more than the line breaks).
    pub fn lines(&self) -> usize {
        self.starts.len()
    }

    /// The line and byte column of `offset`, both from 0; an offset past the end is at the end.
    pub fn line_col(&self, offset: u32) -> (u32, u32) {
        let offset = offset.min(self.len);
        let line = self.starts.partition_point(|start| *start <= offset) - 1;
        let column = offset - self.starts[line];
        (u32::try_from(line).unwrap_or(u32::MAX), column)
    }

    /// The offset of `line` and byte `column`, if the line exists; a column past the end of
    /// the line is at its end.
    pub fn offset(&self, line: u32, column: u32) -> Option<u32> {
        let line = usize::try_from(line).ok()?;
        let start = *self.starts.get(line)?;
        let end = self.starts.get(line + 1).map_or(self.len, |next| next - 1);
        Some((start + column).min(end))
    }
}

/// Where the lines of `file` start; a file without text has one empty line.
#[salsa::tracked(returns(ref))]
pub fn line_index(db: &dyn Db, file: SourceFile) -> Arc<LineIndex> {
    Arc::new(LineIndex::new(file.text(db).as_deref().unwrap_or("")))
}

/// The module a file belongs to, and its source root if it is in one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub module: String,
    pub source_root: Option<SourceRoot>,
}

/// The module and source root of `file`; none outside every module or in an excluded folder.
/// It reads the file's path, not its text.
#[salsa::tracked(returns(ref))]
pub fn locate(db: &dyn Db, file: SourceFile) -> Option<Location> {
    let project = WorkspaceInput::try_get(db)?.project(db).as_ref()?.clone();
    let (module, source_root) = project.locate(file.path(db))?;
    Some(Location {
        module: module.name.clone(),
        source_root: source_root.cloned(),
    })
}

/// A module, by name.
#[salsa::interned(debug)]
pub struct ModuleName<'db> {
    #[returns(ref)]
    pub name: String,
}

/// What a module sees: the modules and libraries it depends on, with those they export, and
/// its SDK.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Dependencies {
    /// In the order they are found: the module's own first, then what they export.
    pub modules: Vec<String>,
    pub libraries: Vec<String>,
    pub sdk: Option<SdkRef>,
}

/// What `module` sees; nothing for a module the project does not have.
#[salsa::tracked(returns(ref))]
pub fn dependencies<'db>(db: &'db dyn Db, module: ModuleName<'db>) -> Dependencies {
    let Some(project) = WorkspaceInput::try_get(db).and_then(|w| w.project(db).clone()) else {
        return Dependencies::default();
    };
    let Some(start) = project.modules.get(module.name(db)) else {
        return Dependencies::default();
    };
    let mut seen = BTreeSet::from([start.name.clone()]);
    let mut found = Dependencies {
        sdk: project.sdk_of(start).cloned(),
        ..Dependencies::default()
    };
    // The module's dependencies, then what each module found exports, breadth first.
    let mut pending: Vec<(&devforge_workspace::Dependency, bool)> =
        start.dependencies.iter().map(|d| (d, true)).collect();
    let mut at = 0;
    while at < pending.len() {
        let (dependency, direct) = pending[at];
        at += 1;
        if !direct && !dependency.exported {
            continue;
        }
        match &dependency.target {
            DependencyTarget::Module(name) => {
                if !seen.insert(name.clone()) {
                    continue;
                }
                if let Some(other) = project.modules.get(name) {
                    found.modules.push(name.clone());
                    pending.extend(other.dependencies.iter().map(|d| (d, false)));
                }
            }
            DependencyTarget::Library(name) => {
                if !found.libraries.contains(name) {
                    found.libraries.push(name.clone());
                }
            }
            DependencyTarget::Sdk => {}
        }
    }
    found
}
