//! Read-only PE32+ parsing used by the runtime export resolver.
//!
//! The parser never loads or executes an image. It validates every table
//! against the owned byte buffer and only reports offsets/RVAs as numbers.
use std::fmt;

pub const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
pub const PE32_PLUS_MAGIC: u16 = 0x20b;
pub const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
pub const IMAGE_SCN_MEM_READ: u32 = 0x4000_0000;
pub const IMAGE_SCN_MEM_WRITE: u32 = 0x8000_0000;
/// Refuse images outside this range before allocating index tables.
pub const MAX_IMAGE_BYTES: usize = 512 * 1024 * 1024;
const MAX_EXPORT_NAMES: u32 = 1_000_000;
const MAX_NAME_LEN: usize = 512;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeError {
    TooSmall,
    NotMz,
    NotPe,
    NotPe32Plus,
    WrongMachine(u16),
    LimitExceeded,
    Truncated(&'static str),
    BadSectionTable,
    BadRva(u32),
    BadExportDirectory,
    BadExportTable(&'static str),
    BadExportName(u32),
    DuplicateExport(String),
}

impl fmt::Display for PeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PeError::TooSmall => write!(f, "文件太小，不是完整 PE"),
            PeError::NotMz => write!(f, "缺少 MZ 头"),
            PeError::NotPe => write!(f, "缺少 PE 签名"),
            PeError::NotPe32Plus => write!(f, "不是 PE32+"),
            PeError::WrongMachine(m) => write!(f, "机器类型不是 AMD64: 0x{m:04x}"),
            PeError::LimitExceeded => write!(f, "映像超出大小上限"),
            PeError::Truncated(what) => write!(f, "PE 结构越界: {what}"),
            PeError::BadSectionTable => write!(f, "节表无效"),
            PeError::BadRva(rva) => write!(f, "RVA 不在映射节内: 0x{rva:x}"),
            PeError::BadExportDirectory => write!(f, "导出目录无效"),
            PeError::BadExportTable(what) => write!(f, "导出表越界: {what}"),
            PeError::BadExportName(rva) => write!(f, "导出名无效: 0x{rva:x}"),
            PeError::DuplicateExport(name) => write!(f, "导出名重复: {name}"),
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
        self.characteristics & IMAGE_SCN_MEM_EXECUTE != 0
    }
    pub fn readable(&self) -> bool {
        self.characteristics & IMAGE_SCN_MEM_READ != 0
    }
    pub fn writable(&self) -> bool {
        self.characteristics & IMAGE_SCN_MEM_WRITE != 0
    }
    /// Virtual span used for RVA containment (some linkers set VirtualSize=0).
    pub fn span(&self) -> u64 {
        self.virtual_size.max(self.raw_size) as u64
    }
    pub fn contains_rva(&self, rva: u32) -> bool {
        let rva = rva as u64;
        rva >= self.virtual_address as u64
            && rva < self.virtual_address as u64 + self.span()
    }
    pub fn raw_range(&self) -> (usize, usize) {
        (
            self.raw_pointer as usize,
            self.raw_pointer as usize + self.raw_size as usize,
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportEntry {
    pub name: String,
    pub ordinal: u32,
    /// Function RVA. For forwarded exports this points inside the export
    /// directory and is not a callable entry point.
    pub rva: u32,
    pub forwarder: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportTable {
    pub base: u32,
    pub function_count: u32,
    pub name_count: u32,
    pub entries: Vec<ExportEntry>,
}

#[derive(Clone, Debug)]
pub struct PeImage<'a> {
    data: &'a [u8],
    pub image_base: u64,
    pub size_of_image: u32,
    pub machine: u16,
    pub sections: Vec<Section>,
    pub export_dir: Option<(u32, u32)>,
    pub exports: ExportTable,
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
            return Err(PeError::LimitExceeded);
        }
        if data.len() < 0x40 {
            return Err(PeError::TooSmall);
        }
        if &data[0..2] != b"MZ" {
            return Err(PeError::NotMz);
        }
        let pe = u32_at(data, 0x3c).ok_or(PeError::TooSmall)? as usize;
        if pe.checked_add(24).map_or(true, |end| end > data.len()) {
            return Err(PeError::Truncated("PE 头"));
        }
        if &data[pe..pe + 4] != b"PE\0\0" {
            return Err(PeError::NotPe);
        }
        let machine = u16_at(data, pe + 4).ok_or(PeError::Truncated("机器类型"))?;
        if machine != IMAGE_FILE_MACHINE_AMD64 {
            return Err(PeError::WrongMachine(machine));
        }
        let section_count = u16_at(data, pe + 6).ok_or(PeError::Truncated("节数"))? as usize;
        let optional_size =
            u16_at(data, pe + 20).ok_or(PeError::Truncated("可选头大小"))? as usize;
        let optional = pe + 24;
        let optional_end = optional
            .checked_add(optional_size)
            .ok_or(PeError::Truncated("可选头"))?;
        if optional_end > data.len() || optional_size < 112 {
            return Err(PeError::Truncated("可选头"));
        }
        let magic = u16_at(data, optional).ok_or(PeError::Truncated("可选头"))?;
        if magic != PE32_PLUS_MAGIC {
            return Err(PeError::NotPe32Plus);
        }
        let image_base = u64_at(data, optional + 24).ok_or(PeError::Truncated("ImageBase"))?;
        let size_of_image =
            u32_at(data, optional + 56).ok_or(PeError::Truncated("SizeOfImage"))?;
        let size_of_headers =
            u32_at(data, optional + 60).ok_or(PeError::Truncated("SizeOfHeaders"))?;
        let num_dirs = u32_at(data, optional + 108).ok_or(PeError::Truncated("目录数"))?;
        if num_dirs > 64 {
            return Err(PeError::BadExportDirectory);
        }
        let mut export_dir = None;
        if num_dirs >= 1 {
            let export_rva =
                u32_at(data, optional + 112).ok_or(PeError::Truncated("导出目录 RVA"))?;
            let export_size =
                u32_at(data, optional + 116).ok_or(PeError::Truncated("导出目录大小"))?;
            if export_rva != 0 && export_size != 0 {
                export_dir = Some((export_rva, export_size));
            }
        }
        if size_of_headers as usize > data.len() {
            return Err(PeError::Truncated("SizeOfHeaders"));
        }
        let section_table = optional_end;
        let section_table_end = section_table
            .checked_add(section_count.saturating_mul(40))
            .ok_or(PeError::BadSectionTable)?;
        if section_table_end > data.len() || section_count > 96 {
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
                .map(|b| {
                    if b.is_ascii_graphic() || *b == b' ' {
                        *b as char
                    } else {
                        '?'
                    }
                })
                .collect::<String>();
            let virtual_size = u32_at(data, at + 8).unwrap();
            let virtual_address = u32_at(data, at + 12).unwrap();
            let raw_size = u32_at(data, at + 16).unwrap();
            let raw_pointer = u32_at(data, at + 20).unwrap();
            let characteristics = u32_at(data, at + 36).unwrap();
            if raw_size != 0 {
                let raw_end = raw_pointer
                    .checked_add(raw_size)
                    .ok_or(PeError::BadSectionTable)? as usize;
                if raw_pointer as usize > data.len() || raw_end > data.len() {
                    return Err(PeError::Truncated("节数据"));
                }
            }
            if virtual_address.checked_add(virtual_size.max(raw_size)).is_none() {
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
        let mut image = PeImage {
            data,
            image_base,
            size_of_image,
            machine,
            sections,
            export_dir,
            exports: ExportTable {
                base: 0,
                function_count: 0,
                name_count: 0,
                entries: Vec::new(),
            },
        };
        image.exports = image.parse_exports()?;
        Ok(image)
    }

    pub fn data(&self) -> &'a [u8] {
        self.data
    }

    pub fn section_for_rva(&self, rva: u32) -> Option<&Section> {
        self.sections.iter().find(|s| s.contains_rva(rva))
    }

    pub fn is_executable_rva(&self, rva: u32) -> bool {
        self.section_for_rva(rva).is_some_and(Section::executable)
    }

    pub fn is_readable_rva(&self, rva: u32) -> bool {
        self.section_for_rva(rva).is_some_and(Section::readable)
    }

    /// True when the RVA falls inside the export directory (forwarder string).
    pub fn is_forwarder_rva(&self, rva: u32) -> bool {
        self.export_dir.is_some_and(|(start, size)| {
            rva >= start
                && (rva as u64) < start as u64 + size as u64
                && rva as u64 >= start as u64
        })
    }

    pub fn rva_to_offset(&self, rva: u32) -> Option<usize> {
        let section = self.section_for_rva(rva)?;
        let delta = (rva - section.virtual_address) as u64;
        if delta >= section.raw_size as u64 {
            return None;
        }
        let offset = section.raw_pointer as u64 + delta;
        if offset >= self.data.len() as u64 {
            return None;
        }
        Some(offset as usize)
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

    pub fn cstr_at_offset(&self, offset: usize, max_len: usize) -> Option<&'a [u8]> {
        let rest = self.data.get(offset..)?;
        let limit = rest.len().min(max_len);
        let end = rest[..limit].iter().position(|b| *b == 0)?;
        Some(&rest[..end])
    }

    fn parse_exports(&self) -> Result<ExportTable, PeError> {
        let Some((dir_rva, dir_size)) = self.export_dir else {
            return Ok(ExportTable {
                base: 0,
                function_count: 0,
                name_count: 0,
                entries: Vec::new(),
            });
        };
        let dir_off = self
            .rva_to_offset(dir_rva)
            .ok_or(PeError::BadExportDirectory)?;
        let dir_end = dir_off
            .checked_add(40)
            .ok_or(PeError::BadExportDirectory)?;
        if dir_end > self.data.len() || dir_size < 40 {
            return Err(PeError::BadExportDirectory);
        }
        let d = self.data;
        let base = u32_at(d, dir_off + 16).ok_or(PeError::BadExportDirectory)?;
        let function_count = u32_at(d, dir_off + 20).ok_or(PeError::BadExportDirectory)?;
        let name_count = u32_at(d, dir_off + 24).ok_or(PeError::BadExportDirectory)?;
        let functions_rva = u32_at(d, dir_off + 28).ok_or(PeError::BadExportDirectory)?;
        let names_rva = u32_at(d, dir_off + 32).ok_or(PeError::BadExportDirectory)?;
        let ordinals_rva = u32_at(d, dir_off + 36).ok_or(PeError::BadExportDirectory)?;
        if name_count > MAX_EXPORT_NAMES || function_count > MAX_EXPORT_NAMES {
            return Err(PeError::BadExportTable("数量超出上限"));
        }
        if name_count == 0 {
            return Ok(ExportTable {
                base,
                function_count,
                name_count,
                entries: Vec::new(),
            });
        }
        let names_off = self
            .rva_to_offset(names_rva)
            .ok_or(PeError::BadExportTable("名称表"))?;
        let ordinals_off = self
            .rva_to_offset(ordinals_rva)
            .ok_or(PeError::BadExportTable("序号表"))?;
        let functions_off = self
            .rva_to_offset(functions_rva)
            .ok_or(PeError::BadExportTable("函数表"))?;
        let names_bytes = name_count as usize * 4;
        let functions_bytes = function_count as usize * 4;
        let ordinals_bytes = name_count as usize * 2;
        if names_off + names_bytes > d.len()
            || ordinals_off + ordinals_bytes > d.len()
            || functions_off + functions_bytes > d.len()
        {
            return Err(PeError::BadExportTable("表越界"));
        }
        let mut entries = Vec::with_capacity(name_count as usize);
        let mut seen = std::collections::HashSet::with_capacity(name_count as usize);
        for i in 0..name_count as usize {
            let name_rva = u32_at(d, names_off + i * 4).unwrap();
            let name_off = self
                .rva_to_offset(name_rva)
                .ok_or(PeError::BadExportName(name_rva))?;
            let raw = self
                .cstr_at_offset(name_off, MAX_NAME_LEN)
                .ok_or(PeError::BadExportName(name_rva))?;
            if raw.is_empty() || !raw.iter().all(|b| b.is_ascii_graphic() || *b == b' ') {
                return Err(PeError::BadExportName(name_rva));
            }
            let name = String::from_utf8_lossy(raw).into_owned();
            if !seen.insert(name.clone()) {
                return Err(PeError::DuplicateExport(name));
            }
            let ordinal_index = u16_at(d, ordinals_off + i * 2).unwrap() as u32;
            if ordinal_index >= function_count {
                return Err(PeError::BadExportTable("序号越界"));
            }
            let function_rva = u32_at(d, functions_off + ordinal_index as usize * 4).unwrap();
            let forwarder = if self.is_forwarder_rva(function_rva) {
                let off = self
                    .rva_to_offset(function_rva)
                    .ok_or(PeError::BadExportTable("转发字符串"))?;
                let raw = self
                    .cstr_at_offset(off, MAX_NAME_LEN)
                    .ok_or(PeError::BadExportTable("转发字符串"))?;
                if raw.is_empty() {
                    return Err(PeError::BadExportTable("转发字符串为空"));
                }
                Some(String::from_utf8_lossy(raw).into_owned())
            } else {
                None
            };
            entries.push(ExportEntry {
                name,
                ordinal: ordinal_index + base,
                rva: function_rva,
                forwarder,
            });
        }
        Ok(ExportTable {
            base,
            function_count,
            name_count,
            entries,
        })
    }

    /// Looks up a named export. Returned entries may be forwarded; callers
    /// that need a callable entry point must check `forwarder.is_none()`.
    pub fn export(&self, name: &str) -> Option<&ExportEntry> {
        self.exports.entries.iter().find(|e| e.name == name)
    }

    pub fn named_export_count(&self) -> usize {
        self.exports.entries.len()
    }

    pub fn executable_sections(&self) -> impl Iterator<Item = &Section> {
        self.sections
            .iter()
            .filter(|s| s.executable() && s.raw_size != 0)
    }

    /// Raw bytes for a section slice; bounds already validated at parse time.
    pub fn section_bytes(&self, section: &Section) -> &'a [u8] {
        let start = section.raw_pointer as usize;
        &self.data[start..start + section.raw_size as usize]
    }

    /// True when `address` belongs to this image's mapped executable range.
    pub fn contains_executable_va(&self, va: u64) -> bool {
        if va < self.image_base {
            return false;
        }
        let offset = va - self.image_base;
        if offset > u32::MAX as u64 {
            return false;
        }
        let rva = offset as u32;
        self.is_executable_rva(rva)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_pe() {
        assert_eq!(PeImage::parse(b"").unwrap_err(), PeError::TooSmall);
        assert_eq!(
            PeImage::parse(&[0u8; 0x80]).unwrap_err(),
            PeError::NotMz
        );
    }

    #[test]
    fn arithmetic_helpers() {
        let s = Section {
            name: ".text".into(),
            virtual_address: 0x1000,
            virtual_size: 0x100,
            raw_pointer: 0x400,
            raw_size: 0x200,
            characteristics: IMAGE_SCN_MEM_EXECUTE | IMAGE_SCN_MEM_READ,
        };
        assert!(s.contains_rva(0x1000));
        assert!(s.contains_rva(0x11ff));
        assert!(!s.contains_rva(0x1200));
        assert!(s.executable() && s.readable() && !s.writable());
    }
}
