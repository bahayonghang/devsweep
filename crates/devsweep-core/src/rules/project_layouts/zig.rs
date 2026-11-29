use super::{bytes, hex, paths_equal, text};
use std::path::Path;

fn record_matches(path: &Path, size: &str, digest: &str) -> bool {
    // std.Build.Cache in Zig 0.14.1 writes little-endian SipHash128(1,3).
    let key = [
        0x33, 0x52, 0xa2, 0x84, 0xcf, 0x17, 0x56, 0x57, 0x01, 0xbb, 0xcd, 0xe4, 0x77, 0xd6, 0xf0,
        0x60,
    ];
    let Some(contents) = bytes(path) else {
        return false;
    };
    if size.parse::<usize>() != Ok(contents.len()) {
        return false;
    }
    let hash = siphasher::sip128::SipHasher13::new_with_key(&key)
        .hash(&contents)
        .as_bytes();
    crate::digest_encoding::hex_digest(hash) == digest
}

pub(super) fn verifies(root: &Path, dir: &Path, manifest: &Path) -> Option<bool> {
    if !hex(manifest.file_stem()?.to_str()?, 32) {
        return None;
    }
    let manifest = text(manifest)?;
    let mut lines = manifest.lines();
    if lines.next()? != "0" {
        return None;
    }
    let build = root.join("build.zig");
    let mut build_matched = false;
    let mut object_matched = false;
    for line in lines {
        let mut fields = line.splitn(6, ' ');
        let size = fields.next()?;
        fields.next()?.parse::<u64>().ok()?;
        fields.next()?.parse::<i128>().ok()?;
        let digest = fields.next()?;
        if !hex(digest, 32) {
            return None;
        }
        let prefix = fields.next()?;
        let path = fields.next()?;
        match prefix {
            "0" if paths_equal(Path::new(path), &build) => {
                if build_matched || !record_matches(&build, size, digest) {
                    return None;
                }
                build_matched = true;
            }
            "2" => {
                let parts: Vec<_> = path.split(['\\', '/']).collect();
                if let ["o", hash, "dependencies.zig"] = parts.as_slice()
                    && hex(hash, 32)
                {
                    if object_matched
                        || !record_matches(
                            &dir.join("o").join(hash).join("dependencies.zig"),
                            size,
                            digest,
                        )
                    {
                        return None;
                    }
                    object_matched = true;
                }
            }
            _ => {}
        }
    }
    Some(build_matched && object_matched)
}
