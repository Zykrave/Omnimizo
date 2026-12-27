//! Minimal PE export table reader used to locate helper exports in the target process.
//!
//! The helper DLL is mapped at a different address inside Explorer, but the relative virtual
//! address (RVA) of an exported function is a property of the file on disk. Reading it from the
//! embedded copy avoids guessing symbol offsets.

/// Return the RVA of `name` exported by the PE image in `dll`, if present.
///
/// Supports both PE32 and PE32+ images. Malformed or truncated input returns `None`.
pub fn exported_function_rva(dll: &[u8], name: &str) -> Option<u32> {
    fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
        Some(u16::from_le_bytes(
            bytes.get(offset..offset.checked_add(2)?)?.try_into().ok()?,
        ))
    }

    fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
        Some(u32::from_le_bytes(
            bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
        ))
    }

    if u16_at(dll, 0)? != 0x5A4D {
        return None;
    }
    let pe_offset = u32_at(dll, 0x3C)? as usize;
    if dll.get(pe_offset..pe_offset.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }

    let coff = pe_offset.checked_add(4)?;
    let section_count = u16_at(dll, coff.checked_add(2)?)? as usize;
    let optional_size = u16_at(dll, coff.checked_add(16)?)? as usize;
    let optional = coff.checked_add(20)?;
    let magic = u16_at(dll, optional)?;
    let directories = match magic {
        0x20B => optional.checked_add(112)?, // PE32+
        0x10B => optional.checked_add(96)?,  // PE32
        _ => return None,
    };
    let export_rva = u32_at(dll, directories)? as usize;
    let export_size = u32_at(dll, directories.checked_add(4)?)? as usize;
    if export_rva == 0 || export_size == 0 {
        return None;
    }

    let section_table = optional.checked_add(optional_size)?;
    let rva_to_offset = |rva: usize| -> Option<usize> {
        for index in 0..section_count {
            let section = section_table.checked_add(index.checked_mul(40)?)?;
            let virtual_size = u32_at(dll, section.checked_add(8)?)? as usize;
            let virtual_address = u32_at(dll, section.checked_add(12)?)? as usize;
            let raw_size = u32_at(dll, section.checked_add(16)?)? as usize;
            let raw_offset = u32_at(dll, section.checked_add(20)?)? as usize;
            let span = virtual_size.max(raw_size);
            if rva >= virtual_address && rva < virtual_address.checked_add(span)? {
                let offset = raw_offset.checked_add(rva - virtual_address)?;
                return (offset < dll.len()).then_some(offset);
            }
        }
        None
    };

    let export_dir = rva_to_offset(export_rva)?;
    let name_count = u32_at(dll, export_dir.checked_add(24)?)? as usize;
    let functions_rva = u32_at(dll, export_dir.checked_add(28)?)? as usize;
    let names_rva = u32_at(dll, export_dir.checked_add(32)?)? as usize;
    let ordinals_rva = u32_at(dll, export_dir.checked_add(36)?)? as usize;

    let functions = rva_to_offset(functions_rva)?;
    let names = rva_to_offset(names_rva)?;
    let ordinals = rva_to_offset(ordinals_rva)?;

    for index in 0..name_count {
        let entry = index.checked_mul(4)?;
        let name_rva = u32_at(dll, names.checked_add(entry)?)? as usize;
        let name_offset = rva_to_offset(name_rva)?;
        let tail = dll.get(name_offset..)?;
        let name_len = tail.iter().position(|&byte| byte == 0)?;
        if &tail[..name_len] != name.as_bytes() {
            continue;
        }
        let ordinal = u16_at(dll, ordinals.checked_add(index.checked_mul(2)?)?)? as usize;
        return u32_at(dll, functions.checked_add(ordinal.checked_mul(4)?)?)
            .filter(|rva| *rva != 0);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_pe_input() {
        assert_eq!(exported_function_rva(b"", "Probe"), None);
        assert_eq!(exported_function_rva(b"not a pe image", "Probe"), None);
    }
}
