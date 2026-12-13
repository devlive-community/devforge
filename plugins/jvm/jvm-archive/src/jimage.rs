//! JDK runtime images (`lib/modules`, the jimage format of JDK 9 and later), read without a
//! JVM. Resources are named `/<module>/<path>` (`/java.base/java/lang/Object.class`).
//!
//! The file holds a header, a perfect hash table (redirects and location offsets), the
//! locations, the strings, then the resources. Its byte order is that of the machine it was
//! built for: the magic tells which.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use devforge_base::Result;

use crate::zipfile::{io_error, malformed};

const MAGIC: u32 = 0xCAFE_DADA;
const HEADER_SIZE: usize = 7 * 4;
const MAJOR_VERSION: u32 = 1;
const HASH_MULTIPLIER: u32 = 0x0100_0193;

/// What starts each compressed form of a resource.
const COMPRESSED_MAGIC: u32 = 0xCAFE_FAFA;
const COMPRESSED_HEADER_SIZE: usize = 4 + 8 + 8 + 4 + 4 + 1;

// The attributes of a location.
const MODULE: usize = 1;
const PARENT: usize = 2;
const BASE: usize = 3;
const EXTENSION: usize = 4;
const OFFSET: usize = 5;
const COMPRESSED: usize = 6;
const UNCOMPRESSED: usize = 7;
const ATTRIBUTES: usize = 8;

/// A resource of the image: where its bytes are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Location {
    offset: u64,
    compressed: u64,
    uncompressed: u64,
}

impl Location {
    /// Its size once read.
    pub fn size(&self) -> u64 {
        self.uncompressed
    }
}

#[derive(Debug)]
pub struct JImage {
    big_endian: bool,
    /// The header and the tables: redirects, offsets, locations and strings.
    index: Vec<u8>,
    table_length: usize,
    locations_at: usize,
    strings_at: usize,
    file: Option<File>,
    /// The bytes of an image read whole, in place of a file.
    bytes: Option<Vec<u8>>,
}

impl JImage {
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path).map_err(|e| io_error(&e, path))?;
        let mut header = [0; HEADER_SIZE];
        file.read_exact(&mut header)
            .map_err(|_| malformed("jimage-truncated"))?;
        let index_size = Self::index_size(&header)?;
        let mut index = vec![0; index_size];
        file.seek(SeekFrom::Start(0))
            .map_err(|e| io_error(&e, path))?;
        file.read_exact(&mut index)
            .map_err(|_| malformed("jimage-truncated"))?;
        Self::new(index, Some(file), None)
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        let header = bytes
            .get(..HEADER_SIZE)
            .ok_or_else(|| malformed("jimage-truncated"))?;
        let index_size = Self::index_size(header)?;
        let index = bytes
            .get(..index_size)
            .ok_or_else(|| malformed("jimage-truncated"))?
            .to_vec();
        Self::new(index, None, Some(bytes))
    }

    /// The size of the header and the tables, from the header.
    fn index_size(header: &[u8]) -> Result<usize> {
        let big_endian = Self::byte_order(header)?;
        let field = |n: usize| -> usize {
            let at = n * 4;
            let bytes = [header[at], header[at + 1], header[at + 2], header[at + 3]];
            let value = if big_endian {
                u32::from_be_bytes(bytes)
            } else {
                u32::from_le_bytes(bytes)
            };
            usize::try_from(value).unwrap_or(usize::MAX)
        };
        if field(1) >> 16 != MAJOR_VERSION as usize {
            return Err(malformed("jimage-version"));
        }
        let table_length = field(4);
        table_length
            .checked_mul(8)
            .and_then(|tables| tables.checked_add(HEADER_SIZE))
            .and_then(|size| size.checked_add(field(5)))
            .and_then(|size| size.checked_add(field(6)))
            .filter(|size| *size <= 1 << 31)
            .ok_or_else(|| malformed("jimage-header"))
    }

    fn byte_order(header: &[u8]) -> Result<bool> {
        let magic = [header[0], header[1], header[2], header[3]];
        if u32::from_le_bytes(magic) == MAGIC {
            Ok(false)
        } else if u32::from_be_bytes(magic) == MAGIC {
            Ok(true)
        } else {
            Err(malformed("jimage-magic"))
        }
    }

    fn new(index: Vec<u8>, file: Option<File>, bytes: Option<Vec<u8>>) -> Result<Self> {
        let big_endian = Self::byte_order(&index)?;
        let mut image = Self {
            big_endian,
            table_length: 0,
            locations_at: 0,
            strings_at: 0,
            index,
            file,
            bytes,
        };
        image.table_length = image.header(4) as usize;
        image.locations_at = HEADER_SIZE + image.table_length * 8;
        image.strings_at = image.locations_at + image.header(5) as usize;
        Ok(image)
    }

    fn u4(&self, at: usize) -> u32 {
        let b = self.index.get(at..at + 4).unwrap_or(&[0; 4]);
        let bytes = [b[0], b[1], b[2], b[3]];
        if self.big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        }
    }

    fn header(&self, n: usize) -> u32 {
        self.u4(n * 4)
    }

    /// How many resources it holds.
    pub fn len(&self) -> usize {
        self.table_length
    }

    pub fn is_empty(&self) -> bool {
        self.table_length == 0
    }

    /// The string at `offset` of the strings table.
    fn string(&self, offset: u64) -> Result<&str> {
        let start = usize::try_from(offset)
            .ok()
            .and_then(|offset| self.strings_at.checked_add(offset))
            .filter(|start| *start <= self.index.len())
            .ok_or_else(|| malformed("jimage-string"))?;
        let rest = &self.index[start..];
        let end = rest
            .iter()
            .position(|b| *b == 0)
            .ok_or_else(|| malformed("jimage-string"))?;
        std::str::from_utf8(&rest[..end]).map_err(|_| malformed("jimage-string"))
    }

    /// The attributes of the location at slot `slot` of the table.
    fn attributes(&self, slot: usize) -> Result<[u64; ATTRIBUTES]> {
        let offset = self.u4(HEADER_SIZE + self.table_length * 4 + slot * 4) as usize;
        let mut at = self
            .locations_at
            .checked_add(offset)
            .filter(|at| *at < self.strings_at)
            .ok_or_else(|| malformed("jimage-location"))?;
        let mut found = [0; ATTRIBUTES];
        while at < self.strings_at {
            let byte = self.index[at];
            let kind = usize::from(byte >> 3);
            if kind == 0 {
                break;
            }
            let len = usize::from(byte & 7) + 1;
            let bytes = self
                .index
                .get(at + 1..at + 1 + len)
                .filter(|_| at + 1 + len <= self.strings_at)
                .ok_or_else(|| malformed("jimage-location"))?;
            let value = bytes.iter().fold(0u64, |v, b| (v << 8) | u64::from(*b));
            // Attributes of later image versions are left alone.
            if let Some(slot) = found.get_mut(kind) {
                *slot = value;
            }
            at += 1 + len;
        }
        Ok(found)
    }

    /// The name of a location: `/module/parent/base.extension`, with the parts it lacks
    /// left out.
    fn name_of(&self, attributes: &[u64; ATTRIBUTES]) -> Result<String> {
        let mut name = String::new();
        if attributes[MODULE] != 0 {
            name.push('/');
            name.push_str(self.string(attributes[MODULE])?);
            name.push('/');
        }
        if attributes[PARENT] != 0 {
            name.push_str(self.string(attributes[PARENT])?);
            name.push('/');
        }
        name.push_str(self.string(attributes[BASE])?);
        if attributes[EXTENSION] != 0 {
            name.push('.');
            name.push_str(self.string(attributes[EXTENSION])?);
        }
        Ok(name)
    }

    /// The names of all its resources, in no order.
    pub fn names(&self) -> Result<Vec<String>> {
        (0..self.table_length)
            .map(|slot| self.name_of(&self.attributes(slot)?))
            .collect()
    }

    /// The modules of the image, from the names of its resources.
    pub fn modules(&self) -> Result<BTreeSet<String>> {
        let mut found = BTreeSet::new();
        for slot in 0..self.table_length {
            let attributes = self.attributes(slot)?;
            if attributes[MODULE] != 0 {
                let module = self.string(attributes[MODULE])?;
                // `/modules/...` and `/packages/...` describe the tree, not modules.
                if module != "modules" && module != "packages" {
                    found.insert(module.to_string());
                }
            }
        }
        Ok(found)
    }

    /// The location of the resource `name` (`/java.base/java/lang/Object.class`).
    pub fn find(&self, name: &str) -> Result<Option<Location>> {
        if self.table_length == 0 {
            return Ok(None);
        }
        let count = self.table_length as u32;
        let redirect = self
            .u4(HEADER_SIZE + (hash(name, HASH_MULTIPLIER) % count) as usize * 4)
            .cast_signed();
        let slot = match redirect {
            0 => return Ok(None),
            r if r < 0 => (-1 - r).cast_unsigned(),
            seed => hash(name, seed.cast_unsigned()) % count,
        };
        let slot = slot as usize;
        if slot >= self.table_length {
            return Err(malformed("jimage-redirect"));
        }
        let attributes = self.attributes(slot)?;
        if self.name_of(&attributes)? != name {
            return Ok(None);
        }
        Ok(Some(Location {
            offset: attributes[OFFSET],
            compressed: attributes[COMPRESSED],
            uncompressed: attributes[UNCOMPRESSED],
        }))
    }

    /// The bytes of the resource `name`, none when there is no such resource.
    pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>> {
        match self.find(name)? {
            Some(location) => self.read_location(location).map(Some),
            None => Ok(None),
        }
    }

    /// The class file of `class` (`java/lang/Object`) in `module`.
    pub fn read_class(&self, module: &str, class: &str) -> Result<Option<Vec<u8>>> {
        self.read(&format!("/{module}/{class}.class"))
    }

    pub fn read_location(&self, location: Location) -> Result<Vec<u8>> {
        let stored = if location.compressed == 0 {
            location.uncompressed
        } else {
            location.compressed
        };
        let bytes = self.read_raw(location.offset, stored)?;
        if location.compressed == 0 {
            return Ok(bytes);
        }
        let bytes = self.decompress(bytes)?;
        if bytes.len() as u64 != location.uncompressed {
            return Err(malformed("jimage-size"));
        }
        Ok(bytes)
    }

    fn read_raw(&self, offset: u64, len: u64) -> Result<Vec<u8>> {
        let start = (self.index.len() as u64)
            .checked_add(offset)
            .ok_or_else(|| malformed("jimage-offset"))?;
        let len = usize::try_from(len)
            .ok()
            .filter(|len| *len <= 1 << 31)
            .ok_or_else(|| malformed("jimage-size"))?;
        if let Some(bytes) = &self.bytes {
            let start = usize::try_from(start).map_err(|_| malformed("jimage-offset"))?;
            return bytes
                .get(start..start.saturating_add(len))
                .filter(|_| start.checked_add(len).is_some())
                .map(<[u8]>::to_vec)
                .ok_or_else(|| malformed("jimage-truncated"));
        }
        let file = self
            .file
            .as_ref()
            .ok_or_else(|| malformed("jimage-closed"))?;
        let mut bytes = vec![0; len];
        read_at(file, &mut bytes, start).map_err(|_| malformed("jimage-truncated"))?;
        Ok(bytes)
    }

    /// Undoes the compressions `jlink --compress` applied, outermost first.
    fn decompress(&self, mut bytes: Vec<u8>) -> Result<Vec<u8>> {
        // Each compression wraps the result of the one before.
        for _ in 0..16 {
            if bytes.len() < COMPRESSED_HEADER_SIZE || self.read_u4(&bytes, 0) != COMPRESSED_MAGIC {
                return Ok(bytes);
            }
            let compressed = self.read_u8(&bytes, 4);
            let uncompressed = self.read_u8(&bytes, 12);
            let decompressor = self.string(u64::from(self.read_u4(&bytes, 20)))?;
            let payload = usize::try_from(compressed)
                .ok()
                .and_then(|len| {
                    bytes.get(COMPRESSED_HEADER_SIZE..COMPRESSED_HEADER_SIZE.checked_add(len)?)
                })
                .ok_or_else(|| malformed("jimage-compressed"))?;
            bytes = match decompressor {
                "zip" => {
                    let mut out =
                        Vec::with_capacity(usize::try_from(uncompressed).unwrap_or(0).min(1 << 26));
                    flate2::read::ZlibDecoder::new(payload)
                        .read_to_end(&mut out)
                        .map_err(|_| malformed("jimage-compressed"))?;
                    out
                }
                other => {
                    return Err(
                        devforge_base::Error::new("jvm.archive.compression-unsupported")
                            .with("compression", other.to_string()),
                    );
                }
            };
            if bytes.len() as u64 != uncompressed {
                return Err(malformed("jimage-compressed"));
            }
        }
        Err(malformed("jimage-compressed"))
    }

    fn read_u4(&self, bytes: &[u8], at: usize) -> u32 {
        let b = [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]];
        if self.big_endian {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        }
    }

    fn read_u8(&self, bytes: &[u8], at: usize) -> u64 {
        let mut b = [0; 8];
        b.copy_from_slice(&bytes[at..at + 8]);
        if self.big_endian {
            u64::from_be_bytes(b)
        } else {
            u64::from_le_bytes(b)
        }
    }
}

/// Reads `buf.len()` bytes at `offset` without moving a shared position, so threads read at
/// once.
#[cfg(unix)]
fn read_at(file: &File, buf: &mut [u8], offset: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, buf, offset)
}

#[cfg(windows)]
fn read_at(file: &File, mut buf: &mut [u8], mut offset: u64) -> std::io::Result<()> {
    while !buf.is_empty() {
        match std::os::windows::fs::FileExt::seek_read(file, buf, offset)? {
            0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            n => {
                buf = &mut buf[n..];
                offset += n as u64;
            }
        }
    }
    Ok(())
}

/// The hash of the image's table, over the UTF-8 bytes of `name`.
pub(crate) fn hash(name: &str, seed: u32) -> u32 {
    let mut value = seed;
    for byte in name.bytes() {
        value = value.wrapping_mul(HASH_MULTIPLIER) ^ u32::from(byte);
    }
    value & 0x7fff_ffff
}
