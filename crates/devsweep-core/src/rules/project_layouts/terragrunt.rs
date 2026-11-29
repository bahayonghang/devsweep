use super::{bytes, hex, text};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

// Terragrunt v0.77.22 encodes a stream of fileManifestEntry {Path,IsDir} values with Go gob.
fn manifest_names_file(manifest: &Path, child: &Path) -> Option<bool> {
    let b = bytes(manifest)?;
    let header = b"\x31\x7f\x03\x01\x01\x11fileManifestEntry\x01\xff\x80\x00\x01\x02\x01\x04Path\x01\x0c\x00\x01\x05IsDir\x01\x02\x00\x00\x00";
    let mut data = b.strip_prefix(header.as_slice())?;
    let record_len = gob_uint(&mut data)?;
    if record_len != data.len() {
        return None;
    }
    data = data.strip_prefix(b"\xff\x80\x01")?;
    let n = gob_uint(&mut data)?;
    let (path, tail) = data.split_at_checked(n)?;
    Some(tail == [0] && super::paths_equal(Path::new(std::str::from_utf8(path).ok()?), child))
}
fn gob_uint(data: &mut &[u8]) -> Option<usize> {
    let (&first, rest) = data.split_first()?;
    *data = rest;
    if first < 128 {
        return Some(first.into());
    }
    let len = 256 - first as usize;
    if len > std::mem::size_of::<usize>() {
        return None;
    }
    let (word, rest) = data.split_at_checked(len)?;
    *data = rest;
    Some(word.iter().fold(0, |n, b| n << 8 | usize::from(*b)))
}

fn exact_children(dir: &Path, names: &[&str]) -> Option<bool> {
    let mut seen = 0;
    for entry in fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        if !names.contains(&entry.file_name().to_str()?) {
            return Some(false);
        }
        seen += 1;
    }
    Some(seen == names.len())
}

pub(super) fn verifies(root: &Path, dir: &Path, versions: &[PathBuf]) -> Option<bool> {
    // Only a single downloaded local module with one source file is qualified.
    // Remote expressions, state files, extra cache slots and mixed modules stay inspect-only.
    let [version_file] = versions else {
        return None;
    };
    let slot = version_file.parent()?;
    let work = slot.parent()?;
    let slot_name = slot.file_name()?.to_str()?;
    let work_name = work.file_name()?.to_str()?;
    let cache_key = |s: &str| {
        s.len() == 27
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    if work.parent()? != dir
        || !cache_key(slot_name)
        || !cache_key(work_name)
        || !exact_children(dir, &[work_name])?
        || !exact_children(work, &[slot_name])?
    {
        return None;
    }
    let hcl = text(&root.join("terragrunt.hcl"))?;
    let stanza = hcl
        .trim()
        .strip_prefix("terraform")?
        .trim()
        .strip_prefix('{')?
        .strip_suffix('}')?
        .trim();
    let source = stanza
        .strip_prefix("source")?
        .trim()
        .strip_prefix('=')?
        .trim()
        .strip_prefix("\"./")?
        .strip_suffix('"')?;
    if source.is_empty()
        || !source
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return None;
    }
    if !exact_children(
        slot,
        &[
            ".terragrunt-source-version",
            ".terragrunt-source-manifest",
            ".terragrunt-module-manifest",
            "terragrunt.hcl",
            "main.tf",
            source,
        ],
    )? || !exact_children(
        &slot.join(source),
        &[".terragrunt-module-manifest", "main.tf"],
    )? {
        return None;
    }
    let original = root.join(source).join("main.tf");
    let input = bytes(&original)?;
    if !exact_children(original.parent()?, &["main.tf"])? {
        return None;
    }
    let mtime = fs::symlink_metadata(&original)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_micros();
    let stamp = text(version_file)?;
    let name = original.to_str()?;
    #[cfg(windows)]
    let name = name.strip_prefix(r"\\?\").unwrap_or(name);
    let calculated = Sha256::digest(format!("{name}:{mtime}").as_bytes());
    Some(
        hex(&stamp, 64)
            && stamp == crate::digest_encoding::hex_digest(calculated)
            && bytes(&slot.join("main.tf"))? == input
            && bytes(&slot.join(source).join("main.tf"))? == input
            && text(&slot.join("terragrunt.hcl"))? == hcl
            && manifest_names_file(
                &slot.join(".terragrunt-source-manifest"),
                &slot.join("main.tf"),
            )?
            && manifest_names_file(
                &slot.join(source).join(".terragrunt-module-manifest"),
                &slot.join(source).join("main.tf"),
            )?,
    )
}
