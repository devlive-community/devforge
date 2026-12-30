//! Files of libraries as language servers show them: a compiled class as declarations, a source
//! in an archive. A server that lists a scheme in `workspace.textDocumentContent.schemes` gives
//! their text (`workspace/textDocumentContent`); their paths keep the URI it named them with
//! (see [`devforge_lsp_bridge::uri::location_path`]). Without such a server, text in an archive
//! is read from there.

use std::sync::{Arc, Weak};

use devforge_base::{Error, Result};
use devforge_lsp_bridge::uri::{decoded, opaque_uri};
use devforge_vfs::{DirEntry, FileKind, FileSystemProvider, Metadata, Vfs, VfsPath};

use crate::language_servers::LanguageServers;

pub struct ServerFiles {
    scheme: String,
    servers: Weak<LanguageServers>,
    vfs: Weak<Vfs>,
}

impl ServerFiles {
    pub fn new(scheme: &str, servers: Weak<LanguageServers>, vfs: &Arc<Vfs>) -> Self {
        Self {
            scheme: scheme.to_string(),
            servers,
            vfs: Arc::downgrade(vfs),
        }
    }

    /// The text at `uri` in an archive the IDE reads itself.
    fn archived(&self, uri: &str) -> Option<Vec<u8>> {
        let path = VfsPath::parse(&decoded(uri)?).ok()?;
        if path.scheme().as_str() == self.scheme {
            return None;
        }
        let bytes = self.vfs.upgrade()?.read(&path).ok()?;
        (!bytes.contains(&0) && std::str::from_utf8(&bytes).is_ok()).then_some(bytes)
    }
}

impl std::fmt::Debug for ServerFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerFiles")
            .field("scheme", &self.scheme)
            .finish_non_exhaustive()
    }
}

impl FileSystemProvider for ServerFiles {
    fn scheme(&self) -> &str {
        &self.scheme
    }

    fn metadata(&self, _path: &VfsPath) -> Result<Metadata> {
        Ok(Metadata {
            kind: FileKind::File,
            len: 0,
            modified_ms: None,
            readonly: true,
            symlink: false,
        })
    }

    fn read(&self, path: &VfsPath) -> Result<Vec<u8>> {
        let name = path.file_name().unwrap_or_default();
        let gone = || Error::new("language.file-unavailable").with("name", name);
        let uri = opaque_uri(&path.to_string()).ok_or_else(gone)?;
        let told = self
            .servers
            .upgrade()
            .and_then(|servers| servers.file_text(&uri));
        told.map(String::into_bytes)
            .or_else(|| self.archived(&uri))
            .ok_or_else(gone)
    }

    fn read_dir(&self, path: &VfsPath) -> Result<Vec<DirEntry>> {
        Err(Error::new("vfs.not-a-directory").with("path", path.to_string()))
    }
}
