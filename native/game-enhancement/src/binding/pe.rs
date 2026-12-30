//! Read-only PE32+ image parsing for on-disk game images. The parser never
//! executes or maps anything; every table is bounds-checked against the
//! borrowed file buffer and only RVAs are reported.
use std::fmt;

pub const MACHINE_AMD64: u16 = 0x8664;
pub const PE32_PLUS_MAGIC: u16 = 0x20b;
pub const SCN_MEM_EXECUTE: u32 = 0x2000_0000;
pub const MAX_IMAGE_BYTES: usize = 512 * 1024 * 1024;
const MAX_EXPORTS: u32 = 1_000_000;
const MAX_SECTIONS: usize = 96;
const MAX_NAME_LEN: usize = 512;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeError {
    TooLarge,
    TooSmall,
    NotMz,
    NotPe,
    NotPe32Plus,
    WrongMachine(u16),
    Truncated(&'static str),
    BadSectionTable,
    BadExportDirectory,
    BadExportTable(&'static str),
    BadExportName(u32),
    DuplicateExport(String),
}

impl fmt::Display for PeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "image exceeds size limit"),
            Self::TooSmall => write!(f, "image is truncated"),
            Self::NotMz => write!(f, "missing MZ header"),
            Self::NotPe => write!(f, "missing PE signature"),
            Self::NotPe32Plus => write!(f, "not PE32+"),
            Self::WrongMachine(m) => write!(f, "machine 0x{m:04x} is not AMD64"),
            Self::Truncated(what) => write!(f, "truncated {what}"),
            Self::BadSectionTable => write!(f, "invalid section table"),
            Self::BadExportDirectory => write!(f, "invalid export directory"),
            Self::BadExportTable(what) => write!(f, "invalid export table: {what}"),
            Self::BadExportName(rva) => write!(f, "invalid export name at 0x{rva:x}"),
            Self::DuplicateExport(name) => write!(f, "duplicate export name: {name}"),
        }
    }
}
impl std::error::Error for PeError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub virtual_address: u32,
    pub virtual_size: u32,
    pub raw_pointer: u32,
    pub raw_size: u32,
    pub characteristics: u32,
}

impl Section {
    pub fn executable(&self) -> bool {
        self.characteristics & SCN_MEM_EXECUTE != 0
    }
    pub fn span(&self) -> u64 {
        self.virtual_size.max(self.raw_size) as u64
    }
    pub fn contains_rva(&self, rva: u32) -> bool {
        let rva = rva as u64;
        rva >= self.virtual_address as u64 && rva < self.virtual_address as u64 + self.span()
    }
    pub fn raw_range(&self) -> (usize, usize) {
        (
            self.raw_pointer as usize,
            self.raw_pointer as usize + self.raw_size as usize,
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Export {
    pub name: String,
    /// Function RVA. Forwarded exports point inside the export directory.
    pub rva: u32,
    pub forwarder: Option<String>,
}

#[derive(Clone, Debug)]
pub struct PeImage<'a> {
    data: &'a [u8],
    pub image_base: u64,
    pub size_of_image: u32,
    pub sections: Vec<Section>,
    pub exports: Vec<Export>,
    export_dir: Option<(u32, u32)>,
}

fn u16_at(data: &[u8], off: usize) -> Option<u16> {
    data.get(off..off + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
}
fn u32_at(data: &[u8], off: usize) -> Option<u32> {
    data.get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn u64_at(data: &[u8], off: usize) -> Option<u64> {
    data.get(off..off + 8)
        .map(|b| u64::from_le_bytes(b.try_into().unwrap()))
}

impl<'a> PeImage<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, PeError> {
        if data.len() > MAX_IMAGE_BYTES {
            return Err(PeError::TooLarge);
        }
        if data.len() < 0x40 {
            return Err(PeError::TooSmall);
        }
        if &data[..2] != b"MZ" {
            return Err(PeError::NotMz);
        }
        let pe = u32_at(data, 0x3c).ok_or(PeError::TooSmall)? as usize;
        if pe
            .checked_add(24)
            .is_none_or(|end| end > data.len())
        {
            return Err(PeError::Truncated("PE header"));
        }
        if &data[pe..pe + 4] != b"PE\0\0" {
            return Err(PeError::NotPe);
        }
        let machine = u16_at(data, pe + 4).ok_or(PeError::Truncated("machine"))?;
        if machine != MACHINE_AMD64 {
            return Err(PeError::WrongMachine(machine));
        }
        let section_count = u16_at(data, pe + 6).ok_or(PeError::Truncated("sections"))? as usize;
        let optional_size = u16_at(data, pe + 20).ok_or(PeError::Truncated("optional size"))? as usize;
        let optional = pe + 24;
        let optional_end = optional
            .checked_add(optional_size)
            .ok_or(PeError::Truncated("optional header"))?;
        if optional_end > data.len() || optional_size < 112 {
            return Err(PeError::Truncated("optional header"));
        }
        if u16_at(data, optional).ok_or(PeError::Truncated("optional header"))? != PE32_PLUS_MAGIC {
            return Err(PeError::NotPe32Plus);
        }
        let image_base = u64_at(data, optional + 24).ok_or(PeError::Truncated("ImageBase"))?;
        let size_of_image = u32_at(data, optional + 56).ok_or(PeError::Truncated("SizeOfImage"))?;
        let size_of_headers = u32_at(data, optional + 60).ok_or(PeError::Truncated("headers"))?;
        let num_dirs = u32_at(data, optional + 108).ok_or(PeError::Truncated("directories"))?;
        if num_dirs > 64 {
            return Err(PeError::BadExportDirectory);
        }
        let mut export_dir = None;
        if num_dirs >= 1 {
            let rva = u32_at(data, optional + 112).ok_or(PeError::Truncated("export dir"))?;
            let size = u32_at(data, optional + 116).ok_or(PeError::Truncated("export dir"))?;
            if rva != 0 && size != 0 {
                export_dir = Some((rva, size));
            }
        }
        if size_of_headers as usize > data.len() {
            return Err(PeError::Truncated("headers"));
        }
        let section_table = optional_end;
        let section_table_end = section_table
            .checked_add(section_count.saturating_mul(40))
            .ok_or(PeError::BadSectionTable)?;
        if section_table_end > data.len() || section_count > MAX_SECTIONS {
            return Err(PeError::BadSectionTable);
        }
        let mut sections = Vec::with_capacity(section_count);
        for index in 0..section_count {
            let at = section_table + index * 40;
            let raw_name = &data[at..at + 8];
            let name = raw_name
                .split(|b| *b == 0)
                .next()
                .unwrap_or(&[])
                .iter()
                .map(|&b| {
                    if b.is_ascii_graphic() || b == b' ' {
                        b as char
                    } else {
                        '?'
                    }
                })
                .collect::<String>();
            let virtual_size = u32_at(data, at + 8).ok_or(PeError::BadSectionTable)?;
            let virtual_address = u32_at(data, at + 12).ok_or(PeError::BadSectionTable)?;
            let raw_size = u32_at(data, at + 16).ok_or(PeError::BadSectionTable)?;
            let raw_pointer = u32_at(data, at + 20).ok_or(PeError::BadSectionTable)?;
            let characteristics = u32_at(data, at + 36).ok_or(PeError::BadSectionTable)?;
            if raw_size != 0 {
                let raw_end = raw_pointer
                    .checked_add(raw_size)
                    .ok_or(PeError::BadSectionTable)? as usize;
                if raw_pointer as usize > data.len() || raw_end > data.len() {
                    return Err(PeError::Truncated("section data"));
                }
            }
            if virtual_address
                .checked_add(virtual_size.max(raw_size))
                .is_none()
            {
                return Err(PeError::BadSectionTable);
            }
            sections.push(Section {
                name,
                virtual_address,
                virtual_size,
                raw_pointer,
                raw_size,
                characteristics,
            });
        }
        let mut image = Self {
            data,
            image_base,
            size_of_image,
            sections,
            exports: Vec::new(),
            export_dir,
        };
        image.exports = image.parse_exports()?;
        Ok(image)
    }

    pub fn data(&self) -> &'a [u8] {
        self.data
    }

    pub fn rva_to_offset(&self, rva: u32) -> Option<usize> {
        let section = self.sections.iter().find(|s| s.contains_rva(rva))?;
        let delta = (rva - section.virtual_address) as u64;
        if delta >= section.raw_size as u64 {
            return None;
        }
        let offset = section.raw_pointer as u64 + delta;
        (offset < self.data.len() as u64).then_some(offset as usize)
    }

    pub fn offset_to_rva(&self, offset: usize) -> Option<u32> {
        for section in &self.sections {
            let (start, end) = section.raw_range();
            if offset >= start && offset < end {
                return Some(section.virtual_address + (offset - start) as u32);
            }
        }
        None
    }

    pub fn cstr_at(&self, offset: usize, max_len: usize) -> Option<&'a [u8]> {
        let rest = self.data.get(offset..)?;
        let limit = rest.len().min(max_len);
        let end = rest[..limit].iter().position(|&b| b == 0)?;
        Some(&rest[..end])
    }

    pub fn is_forwarder_rva(&self, rva: u32) -> bool {
        self.export_dir.is_some_and(|(start, size)| {
            rva >= start && (rva as u64) < start as u64 + size as u64
        })
    }

    pub fn export(&self, name: &str) -> Option<&Export> {
        self.exports.iter().find(|e| e.name == name)
    }

    /// Unique function RVA count across named, non-forwarded exports. The
    /// audited 12-24 image has 251 names sharing 224 RVAs (aliases internally).
    pub fn unique_function_rvas(&self) -> usize {
        let mut set = std::collections::BTreeSet::new();
        for e in &self.exports {
            if e.forwarder.is_none() {
                set.insert(e.rva);
            }
        }
        set.len()
    }

    pub fn executable_sections(&self) -> impl Iterator<Item = &Section> {
        self.sections
            .iter()
            .filter(|s| s.executable() && s.raw_size != 0)
    }

    pub fn section_bytes(&self, section: &Section) -> &'a [u8] {
        let start = section.raw_pointer as usize;
        let end = start + section.raw_size as usize;
        &self.data[start..end]
    }

    pub fn is_executable_rva(&self, rva: u32) -> bool {
        self.sections
            .iter()
            .any(|s| s.contains_rva(rva) && s.executable())
    }

    fn parse_exports(&self) -> Result<Vec<Export>, PeError> {
        let Some((dir_rva, dir_size)) = self.export_dir else {
            return Ok(Vec::new());
        };
        let dir_off = self
            .rva_to_offset(dir_rva)
            .ok_or(PeError::BadExportDirectory)?;
        if dir_size < 40 || dir_off + 40 > self.data.len() {
            return Err(PeError::BadExportDirectory);
        }
        let d = self.data;
        let base = u32_at(d, dir_off + 16).ok_or(PeError::BadExportDirectory)?;
        let function_count = u32_at(d, dir_off + 20).ok_or(PeError::BadExportDirectory)?;
        let name_count = u32_at(d, dir_off + 24).ok_or(PeError::BadExportDirectory)?;
        let functions_rva = u32_at(d, dir_off + 28).ok_or(PeError::BadExportDirectory)?;
        let names_rva = u32_at(d, dir_off + 32).ok_or(PeError::BadExportDirectory)?;
        let ordinals_rva = u32_at(d, dir_off + 36).ok_or(PeError::BadExportDirectory)?;
        if name_count > MAX_EXPORTS || function_count > MAX_EXPORTS {
            return Err(PeError::BadExportTable("count limit"));
        }
        if name_count == 0 {
            return Ok(Vec::new());
        }
        let names_off = self
            .rva_to_offset(names_rva)
            .ok_or(PeError::BadExportTable("names"))?;
        let ordinals_off = self
            .rva_to_offset(ordinals_rva)
            .ok_or(PeError::BadExportTable("ordinals"))?;
        let functions_off = self
            .rva_to_offset(functions_rva)
            .ok_or(PeError::BadExportTable("functions"))?;
        let n = name_count as usize;
        if names_off + n * 4 > d.len()
            || ordinals_off + n * 2 > d.len()
            || functions_off + function_count as usize * 4 > d.len()
        {
            return Err(PeError::BadExportTable("table bounds"));
        }
        let mut entries = Vec::with_capacity(n);
        let mut seen = std::collections::HashSet::with_capacity(n);
        for i in 0..n {
            let name_rva = u32_at(d, names_off + i * 4).unwrap();
            let name_off = self
                .rva_to_offset(name_rva)
                .ok_or(PeError::BadExportName(name_rva))?;
            let raw = self
                .cstr_at(name_off, MAX_NAME_LEN)
                .ok_or(PeError::BadExportName(name_rva))?;
            if raw.is_empty()
                || !raw
                    .iter()
                    .all(|&b| b.is_ascii_graphic() || b == b' ')
            {
                return Err(PeError::BadExportName(name_rva));
            }
            let name = String::from_utf8_lossy(raw).into_owned();
            if !seen.insert(name.clone()) {
                return Err(PeError::DuplicateExport(name));
            }
            let ordinal_index = u16_at(d, ordinals_off + i * 2).unwrap() as u32;
            if ordinal_index >= function_count {
                return Err(PeError::BadExportTable("ordinal"));
            }
            let rva = u32_at(d, functions_off + ordinal_index as usize * 4).unwrap();
            let forwarder = if self.is_forwarder_rva(rva) {
                let off = self
                    .rva_to_offset(rva)
                    .ok_or(PeError::BadExportTable("forwarder"))?;
                let raw = self
                    .cstr_at(off, MAX_NAME_LEN)
                    .ok_or(PeError::BadExportTable("forwarder"))?;
                if raw.is_empty() {
                    return Err(PeError::BadExportTable("empty forwarder"));
                }
                Some(String::from_utf8_lossy(raw).into_owned())
            } else {
                None
            };
            entries.push(Export {
                name,
                rva,
                forwarder,
            });
            let _ = base;
        }
        Ok(entries)
    }
}
