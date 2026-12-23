//! Replace the icon resources inside an unpacked `chrome.exe`.
//!
//! The Ungoogled Chromium zip is checksummed before it is extracted. This
//! patch runs only on the extracted executable, so the archive digest still
//! matches the official release. Windows then reads the Doogle Pro icon from
//! the exe itself for the taskbar, Alt-Tab, and pinned shortcuts.

use std::fs;
use std::path::Path;

const RT_ICON: u32 = 3;
const RT_GROUP_ICON: u32 = 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconPatch {
    Patched,
    SkippedNotPe,
}

pub fn patch_exe_icon(path: &Path, ico: &[u8]) -> Result<IconPatch, String> {
    let mut bytes = fs::read(path).map_err(|err| err.to_string())?;
    if bytes.len() < 64 || &bytes[0..2] != b"MZ" {
        return Ok(IconPatch::SkippedNotPe);
    }
    patch_pe_bytes(&mut bytes, ico)?;
    fs::write(path, &bytes).map_err(|err| err.to_string())?;
    Ok(IconPatch::Patched)
}

pub fn patch_pe_bytes(pe: &mut Vec<u8>, ico: &[u8]) -> Result<(), String> {
    let images = parse_ico(ico)?;
    let layout = parse_layout(pe)?;
    let rsrc = layout
        .sections
        .iter()
        .position(|section| section.name == ".rsrc")
        .ok_or_else(|| "executable has no .rsrc section".to_string())?;
    let section = layout.sections[rsrc].clone();
    let tree = parse_resource_tree(pe, &section)?;
    let rebuilt = rebuild_tree(tree, &images)?;
    let new_rsrc = emit_resources(&rebuilt, section.virtual_address)?;
    splice_section(pe, &layout, rsrc, &new_rsrc.bytes)?;
    Ok(())
}

#[derive(Clone)]
struct IcoImage {
    width: u8,
    height: u8,
    planes: u16,
    bit_count: u16,
    bytes: Vec<u8>,
}

fn parse_ico(ico: &[u8]) -> Result<Vec<IcoImage>, String> {
    if ico.len() < 6 {
        return Err("icon file is too small".into());
    }
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    if ico.len() < 6 + count * 16 {
        return Err("icon directory is truncated".into());
    }
    let mut images = Vec::new();
    for index in 0..count {
        let entry = 6 + index * 16;
        let bytes_in_res =
            u32::from_le_bytes(ico[entry + 8..entry + 12].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(ico[entry + 12..entry + 16].try_into().unwrap()) as usize;
        if offset + bytes_in_res > ico.len() {
            return Err("icon image is truncated".into());
        }
        images.push(IcoImage {
            width: ico[entry],
            height: ico[entry + 1],
            planes: u16::from_le_bytes([ico[entry + 4], ico[entry + 5]]),
            bit_count: u16::from_le_bytes([ico[entry + 6], ico[entry + 7]]),
            bytes: ico[offset..offset + bytes_in_res].to_vec(),
        });
    }
    if images.is_empty() {
        return Err("icon file has no images".into());
    }
    Ok(images)
}

#[derive(Clone)]
struct Section {
    name: String,
    virtual_size: u32,
    virtual_address: u32,
    raw_size: u32,
    raw_ptr: u32,
    header_offset: usize,
}

struct Layout {
    pe_offset: usize,
    #[allow(dead_code)]
    optional_size: usize,
    #[allow(dead_code)]
    number_of_sections: usize,
    section_alignment: u32,
    file_alignment: u32,
    sections: Vec<Section>,
    is_pe32_plus: bool,
}

fn parse_layout(pe: &[u8]) -> Result<Layout, String> {
    let pe_offset = u32::from_le_bytes(pe[0x3c..0x40].try_into().unwrap()) as usize;
    if pe.get(pe_offset..pe_offset + 4) != Some(b"PE\0\0") {
        return Err("not a PE executable".into());
    }
    let file_header = pe_offset + 4;
    let number_of_sections =
        u16::from_le_bytes(pe[file_header + 2..file_header + 4].try_into().unwrap()) as usize;
    let optional_size =
        u16::from_le_bytes(pe[file_header + 16..file_header + 18].try_into().unwrap()) as usize;
    let optional = file_header + 20;
    let magic = u16::from_le_bytes(pe[optional..optional + 2].try_into().unwrap());
    let is_pe32_plus = magic == 0x20b;
    if magic != 0x10b && magic != 0x20b {
        return Err(format!("unknown PE magic {magic:#x}"));
    }
    let section_alignment =
        u32::from_le_bytes(pe[optional + 32..optional + 36].try_into().unwrap());
    let file_alignment = u32::from_le_bytes(pe[optional + 36..optional + 40].try_into().unwrap());
    let mut sections = Vec::new();
    let table = optional + optional_size;
    for index in 0..number_of_sections {
        let header_offset = table + index * 40;
        let name = pe[header_offset..header_offset + 8]
            .split(|byte| *byte == 0)
            .next()
            .unwrap_or_default();
        let name = String::from_utf8_lossy(name).to_string();
        sections.push(Section {
            name,
            virtual_size: u32::from_le_bytes(
                pe[header_offset + 8..header_offset + 12]
                    .try_into()
                    .unwrap(),
            ),
            virtual_address: u32::from_le_bytes(
                pe[header_offset + 12..header_offset + 16]
                    .try_into()
                    .unwrap(),
            ),
            raw_size: u32::from_le_bytes(
                pe[header_offset + 16..header_offset + 20]
                    .try_into()
                    .unwrap(),
            ),
            raw_ptr: u32::from_le_bytes(
                pe[header_offset + 20..header_offset + 24]
                    .try_into()
                    .unwrap(),
            ),
            header_offset,
        });
    }
    Ok(Layout {
        pe_offset,
        optional_size,
        number_of_sections,
        section_alignment,
        file_alignment: file_alignment.max(512),
        sections,
        is_pe32_plus,
    })
}

#[derive(Clone)]
struct ResNode {
    id: u32,
    name: Option<String>,
    children: Vec<ResNode>,
    data: Option<Vec<u8>>,
}

fn parse_resource_tree(pe: &[u8], section: &Section) -> Result<Vec<ResNode>, String> {
    fn walk(pe: &[u8], section: &Section, offset: usize) -> Result<Vec<ResNode>, String> {
        if offset + 16 > section.raw_size as usize {
            return Err("resource directory is truncated".into());
        }
        let base = section.raw_ptr as usize + offset;
        let named = u16::from_le_bytes(pe[base + 12..base + 14].try_into().unwrap()) as usize;
        let ids = u16::from_le_bytes(pe[base + 14..base + 16].try_into().unwrap()) as usize;
        let mut nodes = Vec::new();
        for index in 0..(named + ids) {
            let entry = base + 16 + index * 8;
            let name_field = u32::from_le_bytes(pe[entry..entry + 4].try_into().unwrap());
            let offset_field = u32::from_le_bytes(pe[entry + 4..entry + 8].try_into().unwrap());
            let (id, name) = if name_field & 0x8000_0000 != 0 {
                let name_off = (name_field & 0x7fff_ffff) as usize;
                (0, Some(read_res_string(pe, section, name_off)?))
            } else {
                (name_field, None)
            };
            if offset_field & 0x8000_0000 != 0 {
                let child_off = (offset_field & 0x7fff_ffff) as usize;
                nodes.push(ResNode {
                    id,
                    name,
                    children: walk(pe, section, child_off)?,
                    data: None,
                });
            } else {
                let data_entry = section.raw_ptr as usize + offset_field as usize;
                let rva = u32::from_le_bytes(pe[data_entry..data_entry + 4].try_into().unwrap());
                let size =
                    u32::from_le_bytes(pe[data_entry + 4..data_entry + 8].try_into().unwrap())
                        as usize;
                let file_off = rva_to_offset(section, rva)?;
                if file_off + size > pe.len() {
                    return Err("resource data is truncated".into());
                }
                nodes.push(ResNode {
                    id,
                    name,
                    children: Vec::new(),
                    data: Some(pe[file_off..file_off + size].to_vec()),
                });
            }
        }
        Ok(nodes)
    }
    walk(pe, section, 0)
}

fn read_res_string(pe: &[u8], section: &Section, offset: usize) -> Result<String, String> {
    let start = section.raw_ptr as usize + offset;
    if start + 2 > pe.len() {
        return Err("resource name is truncated".into());
    }
    let len = u16::from_le_bytes([pe[start], pe[start + 1]]) as usize;
    let bytes = &pe[start + 2..start + 2 + len * 2];
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
        .collect();
    Ok(String::from_utf16_lossy(&units))
}

fn rva_to_offset(section: &Section, rva: u32) -> Result<usize, String> {
    if rva < section.virtual_address {
        return Err("resource RVA is outside .rsrc".into());
    }
    Ok((section.raw_ptr + (rva - section.virtual_address)) as usize)
}

fn rebuild_tree(mut tree: Vec<ResNode>, images: &[IcoImage]) -> Result<Vec<ResNode>, String> {
    tree.retain(|node| node.id != RT_ICON && node.id != RT_GROUP_ICON);
    let mut icons = Vec::new();
    for (index, image) in images.iter().enumerate() {
        icons.push(ResNode {
            id: (index as u32) + 1,
            name: None,
            children: vec![ResNode {
                id: 0x0409,
                name: None,
                children: Vec::new(),
                data: Some(image.bytes.clone()),
            }],
            data: None,
        });
    }
    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&(images.len() as u16).to_le_bytes());
    for (index, image) in images.iter().enumerate() {
        group.push(image.width);
        group.push(image.height);
        group.push(0);
        group.push(0);
        group.extend_from_slice(&image.planes.to_le_bytes());
        group.extend_from_slice(&image.bit_count.to_le_bytes());
        group.extend_from_slice(&(image.bytes.len() as u32).to_le_bytes());
        group.extend_from_slice(&((index as u16) + 1).to_le_bytes());
    }
    tree.push(ResNode {
        id: RT_ICON,
        name: None,
        children: icons,
        data: None,
    });
    tree.push(ResNode {
        id: RT_GROUP_ICON,
        name: None,
        children: vec![ResNode {
            id: 1,
            name: None,
            children: vec![ResNode {
                id: 0x0409,
                name: None,
                children: Vec::new(),
                data: Some(group),
            }],
            data: None,
        }],
        data: None,
    });
    tree.sort_by_key(|node| node.id);
    Ok(tree)
}

struct Placed {
    bytes: Vec<u8>,
}

fn emit_resources(tree: &[ResNode], section_va: u32) -> Result<Placed, String> {
    let mut directories = Vec::new();
    let mut strings = Vec::new();
    let mut data_entries: Vec<Vec<u8>> = Vec::new();
    fn dir_size(nodes: &[ResNode]) -> usize {
        16 + nodes.len() * 8
    }
    fn reserve(
        nodes: &[ResNode],
        directories: &mut Vec<u8>,
        strings: &mut Vec<u8>,
        data_entries: &mut Vec<Vec<u8>>,
    ) {
        let start = directories.len();
        directories.resize(start + dir_size(nodes), 0);
        let named = nodes.iter().filter(|node| node.name.is_some()).count() as u16;
        let ids = nodes.len() as u16 - named;
        directories[start + 12..start + 14].copy_from_slice(&named.to_le_bytes());
        directories[start + 14..start + 16].copy_from_slice(&ids.to_le_bytes());
        for (index, node) in nodes.iter().enumerate() {
            let entry = start + 16 + index * 8;
            if let Some(name) = &node.name {
                let name_at = strings.len() as u32;
                let mut encoded = Vec::new();
                encoded.extend_from_slice(&(name.encode_utf16().count() as u16).to_le_bytes());
                for unit in name.encode_utf16() {
                    encoded.extend_from_slice(&unit.to_le_bytes());
                }
                strings.extend_from_slice(&encoded);
                directories[entry..entry + 4]
                    .copy_from_slice(&(0x8000_0000 | name_at).to_le_bytes());
            } else {
                directories[entry..entry + 4].copy_from_slice(&node.id.to_le_bytes());
            }
            if let Some(data) = &node.data {
                let data_at = data_entries.len() as u32;
                data_entries.push(data.clone());
                directories[entry + 4..entry + 8].copy_from_slice(&data_at.to_le_bytes());
            } else {
                let child_at = directories.len() as u32;
                directories[entry + 4..entry + 8]
                    .copy_from_slice(&(0x8000_0000 | child_at).to_le_bytes());
                reserve(&node.children, directories, strings, data_entries);
            }
        }
    }
    reserve(tree, &mut directories, &mut strings, &mut data_entries);
    let directory_len = directories.len();
    fn patch_entries(
        nodes_offset: usize,
        directories: &mut [u8],
        directory_len: usize,
        data_base: usize,
    ) {
        let named = u16::from_le_bytes(
            directories[nodes_offset + 12..nodes_offset + 14]
                .try_into()
                .unwrap(),
        ) as usize;
        let ids = u16::from_le_bytes(
            directories[nodes_offset + 14..nodes_offset + 16]
                .try_into()
                .unwrap(),
        ) as usize;
        for index in 0..(named + ids) {
            let entry = nodes_offset + 16 + index * 8;
            let name_field = u32::from_le_bytes(directories[entry..entry + 4].try_into().unwrap());
            if name_field & 0x8000_0000 != 0 {
                let relocated = 0x8000_0000 | (directory_len as u32 + (name_field & 0x7fff_ffff));
                directories[entry..entry + 4].copy_from_slice(&relocated.to_le_bytes());
            }
            let offset_field =
                u32::from_le_bytes(directories[entry + 4..entry + 8].try_into().unwrap());
            if offset_field & 0x8000_0000 != 0 {
                patch_entries(
                    (offset_field & 0x7fff_ffff) as usize,
                    directories,
                    directory_len,
                    data_base,
                );
            } else {
                let real = (data_base + offset_field as usize * 16) as u32;
                directories[entry + 4..entry + 8].copy_from_slice(&real.to_le_bytes());
            }
        }
    }
    while strings.len() % 4 != 0 {
        strings.push(0);
    }
    let data_base = directory_len + strings.len();
    patch_entries(0, &mut directories, directory_len, data_base);
    let blob_base = align_up(data_base + data_entries.len() * 16, 8);
    let mut bytes = vec![0u8; blob_base];
    bytes[..directory_len].copy_from_slice(&directories);
    bytes[directory_len..directory_len + strings.len()].copy_from_slice(&strings);
    let mut cursor = blob_base;
    for (index, blob) in data_entries.iter().enumerate() {
        let record = data_base + index * 16;
        let data_rva = section_va + cursor as u32;
        bytes[record..record + 4].copy_from_slice(&data_rva.to_le_bytes());
        bytes[record + 4..record + 8].copy_from_slice(&(blob.len() as u32).to_le_bytes());
        cursor += blob.len();
        while cursor % 8 != 0 {
            cursor += 1;
        }
    }
    cursor = blob_base;
    for blob in &data_entries {
        bytes.extend_from_slice(blob);
        while bytes.len() % 8 != 0 {
            bytes.push(0);
        }
        cursor += blob.len();
        while cursor % 8 != 0 {
            cursor += 1;
        }
    }
    Ok(Placed { bytes })
}

fn align_up(value: usize, align: usize) -> usize {
    if align == 0 {
        return value;
    }
    (value + align - 1) & !(align - 1)
}

fn splice_section(
    pe: &mut Vec<u8>,
    layout: &Layout,
    index: usize,
    new_rsrc: &[u8],
) -> Result<(), String> {
    let section = &layout.sections[index];
    let file_align = layout.file_alignment as usize;
    let new_raw = align_up(new_rsrc.len(), file_align);
    let old_raw = section.raw_size as usize;
    let raw_ptr = section.raw_ptr as usize;
    if raw_ptr + old_raw > pe.len() {
        return Err("resource section is truncated".into());
    }
    let shrinks = new_raw < old_raw || (new_rsrc.len() as u32) < section.virtual_size;
    let kept_raw = if shrinks { old_raw } else { new_raw };
    let growth = kept_raw as isize - old_raw as isize;
    if growth > 0 {
        let extra = growth as usize;
        pe.splice(
            raw_ptr + old_raw..raw_ptr + old_raw,
            std::iter::repeat(0).take(extra),
        );
        for later in layout.sections.iter().skip(index + 1) {
            let field = later.header_offset + 20;
            let old = u32::from_le_bytes(pe[field..field + 4].try_into().unwrap());
            pe[field..field + 4].copy_from_slice(&(old + extra as u32).to_le_bytes());
        }
    }
    pe[raw_ptr..raw_ptr + new_rsrc.len()].copy_from_slice(new_rsrc);
    let clear_end = (raw_ptr + kept_raw).min(pe.len());
    if clear_end > raw_ptr + new_rsrc.len() {
        for byte in &mut pe[raw_ptr + new_rsrc.len()..clear_end] {
            *byte = 0;
        }
    }
    let header = section.header_offset;
    if !shrinks {
        pe[header + 8..header + 12].copy_from_slice(&(new_rsrc.len() as u32).to_le_bytes());
        pe[header + 16..header + 20].copy_from_slice(&(new_raw as u32).to_le_bytes());
        let optional = layout.pe_offset + 24;
        let size_of_image_off = optional + 56;
        let last = layout.sections.last().unwrap();
        let end = if index + 1 == layout.sections.len() {
            section.virtual_address
                + align_up(new_rsrc.len(), layout.section_alignment as usize) as u32
        } else {
            last.virtual_address
                + align_up(
                    last.virtual_size as usize,
                    layout.section_alignment as usize,
                ) as u32
        };
        pe[size_of_image_off..size_of_image_off + 4].copy_from_slice(&end.to_le_bytes());
    }
    let _ = layout.is_pe32_plus;
    Ok(())
}

/// Restore `.rsrc` sizes after 1.0.5 or earlier shrank them below the PE
/// resource directory. Windows rejects that executable as not a Win32 app.
pub fn repair_shrunk_resources(path: &Path) -> Result<bool, String> {
    let mut pe = fs::read(path).map_err(|err| err.to_string())?;
    if pe.len() < 64 || &pe[0..2] != b"MZ" {
        return Ok(false);
    }
    let layout = parse_layout(&pe)?;
    let Some(index) = layout
        .sections
        .iter()
        .position(|section| section.name == ".rsrc")
    else {
        return Ok(false);
    };
    let section = layout.sections[index].clone();
    let (dir_rva, dir_size) = resource_directory(&pe, &layout)?;
    if dir_rva != section.virtual_address || dir_size == 0 || section.virtual_size >= dir_size {
        return Ok(false);
    }
    let header = section.header_offset;
    pe[header + 8..header + 12].copy_from_slice(&dir_size.to_le_bytes());
    let mut raw = align_up(dir_size as usize, layout.file_alignment as usize) as u32;
    if let Some(next) = layout.sections.get(index + 1) {
        if next.raw_ptr > section.raw_ptr {
            raw = raw.min(next.raw_ptr - section.raw_ptr);
        }
    }
    let eof_room = (pe.len() as u32).saturating_sub(section.raw_ptr);
    raw = raw.min(eof_room);
    pe[header + 16..header + 20].copy_from_slice(&raw.to_le_bytes());
    fs::write(path, &pe).map_err(|err| err.to_string())?;
    Ok(true)
}

fn resource_directory(pe: &[u8], layout: &Layout) -> Result<(u32, u32), String> {
    let optional = layout.pe_offset + 24;
    let directory = optional + if layout.is_pe32_plus { 112 } else { 96 };
    let entry = directory + 2 * 8;
    if entry + 8 > pe.len() {
        return Err("resource directory entry is truncated".into());
    }
    let rva = u32::from_le_bytes(pe[entry..entry + 4].try_into().unwrap());
    let size = u32::from_le_bytes(pe[entry + 4..entry + 8].try_into().unwrap());
    Ok((rva, size))
}

pub fn icon_group_mentions(pe: &[u8], needle: &[u8]) -> bool {
    pe.windows(needle.len()).any(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section_header(name: &str, vsize: u32, va: u32, raw: u32, ptr: u32) -> [u8; 40] {
        let mut bytes = [0u8; 40];
        let raw_name = name.as_bytes();
        bytes[..raw_name.len()].copy_from_slice(raw_name);
        bytes[8..12].copy_from_slice(&vsize.to_le_bytes());
        bytes[12..16].copy_from_slice(&va.to_le_bytes());
        bytes[16..20].copy_from_slice(&raw.to_le_bytes());
        bytes[20..24].copy_from_slice(&ptr.to_le_bytes());
        bytes
    }

    fn tiny_icon(marker: u8) -> Vec<u8> {
        sized_icon(marker, 16)
    }

    fn sized_icon(marker: u8, edge: u8) -> Vec<u8> {
        let edge = edge as usize;
        let mut dib = vec![0u8; 40 + edge * edge * 4 + edge * 4];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&(edge as i32).to_le_bytes());
        dib[8..12].copy_from_slice(&((edge * 2) as i32).to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        for pixel in dib[40..40 + 64.min(edge * edge * 4)].chunks_mut(4) {
            pixel[0] = marker;
            pixel[3] = 255;
        }
        let mut ico = vec![0, 0, 1, 0, 1, 0];
        ico.extend_from_slice(&[edge as u8, edge as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend_from_slice(&(dib.len() as u32).to_le_bytes());
        ico.extend_from_slice(&22u32.to_le_bytes());
        ico.extend_from_slice(&dib);
        ico
    }

    fn rsrc_sizes(pe: &[u8]) -> (u32, u32) {
        let layout = parse_layout(pe).unwrap();
        let section = layout
            .sections
            .iter()
            .find(|section| section.name == ".rsrc")
            .unwrap();
        (section.virtual_size, section.raw_size)
    }

    fn pe_with_icon(ico: &[u8]) -> Vec<u8> {
        let images = parse_ico(ico).unwrap();
        let tree = rebuild_tree(Vec::new(), &images).unwrap();
        let rsrc = emit_resources(&tree, 0x2000).unwrap().bytes;
        let raw_size = align_up(rsrc.len().max(0x200), 0x200);
        let mut pe = vec![0u8; 0x400];
        pe[0] = b'M';
        pe[1] = b'Z';
        pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        pe[0x86..0x88].copy_from_slice(&2u16.to_le_bytes());
        pe[0x94..0x96].copy_from_slice(&0xF0u16.to_le_bytes());
        pe[0x98..0x9a].copy_from_slice(&0x20bu16.to_le_bytes());
        pe[0x98 + 32..0x98 + 36].copy_from_slice(&0x1000u32.to_le_bytes());
        pe[0x98 + 36..0x98 + 40].copy_from_slice(&0x200u32.to_le_bytes());
        pe[0x98 + 56..0x98 + 60].copy_from_slice(&0x4000u32.to_le_bytes());
        pe[0x98 + 108..0x98 + 112].copy_from_slice(&16u32.to_le_bytes());
        pe[0x98 + 112 + 2 * 8..0x98 + 112 + 2 * 8 + 4].copy_from_slice(&0x2000u32.to_le_bytes());
        pe[0x98 + 112 + 2 * 8 + 4..0x98 + 112 + 2 * 8 + 8]
            .copy_from_slice(&(rsrc.len() as u32).to_le_bytes());
        let rsrc_header =
            section_header(".rsrc", rsrc.len() as u32, 0x2000, raw_size as u32, 0x400);
        let reloc_header = section_header(".reloc", 0x100, 0x3000, 0x200, 0x400 + raw_size as u32);
        pe[0x188..0x188 + 40].copy_from_slice(&rsrc_header);
        pe[0x188 + 40..0x188 + 80].copy_from_slice(&reloc_header);
        pe.extend_from_slice(&rsrc);
        while pe.len() < 0x400 + raw_size {
            pe.push(0);
        }
        pe.extend(std::iter::repeat(0xAB).take(0x200));
        pe
    }

    #[test]
    fn replaces_the_icon_after_the_archive_would_have_been_verified() {
        let old = tiny_icon(0x11);
        let new = tiny_icon(0x5A);
        let mut pe = pe_with_icon(&old);
        assert!(icon_group_mentions(&pe, &[0x11, 0, 0, 255]));
        patch_pe_bytes(&mut pe, &new).unwrap();
        assert!(icon_group_mentions(&pe, &[0x5A, 0, 0, 255]));
        assert!(!icon_group_mentions(&pe, &[0x11, 0, 0, 255]));
        assert_eq!(&pe[pe.len() - 4..], &[0xAB, 0xAB, 0xAB, 0xAB]);
    }

    #[test]
    fn smaller_icon_does_not_shrink_the_resource_section() {
        let old = sized_icon(0x11, 48);
        let new = sized_icon(0x5A, 16);
        let mut pe = pe_with_icon(&old);
        let before = rsrc_sizes(&pe);
        patch_pe_bytes(&mut pe, &new).unwrap();
        let after = rsrc_sizes(&pe);
        assert_eq!(after, before);
        assert!(icon_group_mentions(&pe, &[0x5A, 0, 0, 255]));
        assert_eq!(&pe[pe.len() - 4..], &[0xAB, 0xAB, 0xAB, 0xAB]);
    }

    #[test]
    fn repair_restores_a_resource_section_shrunk_by_an_older_patch() {
        let dir = crate::util::test_dir("peicon-repair");
        let path = dir.join("chrome.exe");
        let mut pe = pe_with_icon(&sized_icon(0x22, 32));
        let layout = parse_layout(&pe).unwrap();
        let section = layout
            .sections
            .iter()
            .find(|section| section.name == ".rsrc")
            .unwrap()
            .clone();
        let (_, dir_size) = resource_directory(&pe, &layout).unwrap();
        assert!(dir_size > 16);
        let header = section.header_offset;
        pe[header + 8..header + 12].copy_from_slice(&16u32.to_le_bytes());
        pe[header + 16..header + 20].copy_from_slice(&16u32.to_le_bytes());
        std::fs::write(&path, &pe).unwrap();
        assert!(repair_shrunk_resources(&path).unwrap());
        let repaired = std::fs::read(&path).unwrap();
        let (virtual_size, raw_size) = rsrc_sizes(&repaired);
        assert_eq!(virtual_size, dir_size);
        assert_eq!(
            raw_size,
            align_up(dir_size as usize, layout.file_alignment as usize) as u32
        );
        assert!(!repair_shrunk_resources(&path).unwrap());
    }

    #[test]
    fn non_pe_launcher_stubs_are_left_alone() {
        let dir = crate::util::test_dir("peicon");
        let path = dir.join("chrome.exe");
        std::fs::write(&path, b"not a pe").unwrap();
        let outcome = patch_exe_icon(&path, &crate::icon::build_ico()).unwrap();
        assert_eq!(outcome, IconPatch::SkippedNotPe);
        assert_eq!(std::fs::read(&path).unwrap(), b"not a pe");
    }
}
