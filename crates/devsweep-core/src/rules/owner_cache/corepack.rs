use super::*;
use sha2::{Digest, Sha512};
use std::io::Read;

pub(super) fn verified_cache(home: &Path, proof: &mut Footprint) -> Result<PathBuf> {
    let base = env_path("COREPACK_HOME").unwrap_or_else(|| {
        env_path("XDG_CACHE_HOME")
            .or_else(|| env_path("LOCALAPPDATA"))
            .unwrap_or_else(|| {
                home.join(if cfg!(windows) {
                    "AppData/Local"
                } else {
                    ".cache"
                })
            })
            .join("node/corepack")
    });
    cache_base(home, &base, &["node/corepack"])?;
    let root = base.join("v1");
    checked_dir(&root)?;
    // The reviewed single-file Yarn distribution has an independently checkable
    // content digest. A package tree or any unrecognized sibling stays intact.
    let managers = children(&root)?;
    if managers.is_empty() {
        proof.empty = true;
        return Ok(root);
    }
    ensure!(
        managers == [root.join("yarn")],
        "Corepack cache is empty or contains an unverified manager layout"
    );
    let yarn = &managers[0];
    checked_dir(yarn)?;
    let versions = children(yarn)?;
    ensure!(
        !versions.is_empty() && versions.len() <= 128,
        "empty or oversized Corepack cache"
    );
    let mut bytes = 0u64;
    for version in versions {
        checked_dir(&version)?;
        let name = version
            .file_name()
            .and_then(|s| s.to_str())
            .context("invalid manager version")?;
        ensure!(
            name.split('.').count() == 3
                && name
                    .split('.')
                    .all(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())),
            "unknown cached manager version"
        );
        let marker = version.join(".corepack");
        let payload = version.join("yarn.js");
        ensure!(
            children(&version)? == [marker.clone(), payload.clone()],
            "unexpected files in cached manager"
        );
        for path in [&marker, &payload] {
            let e = inspect_entry_no_follow(path, &SystemPathReparseProbe)?;
            ensure!(
                e.safety == PathSafety::Safe && e.is_file,
                "redirected or invalid Corepack file"
            );
        }
        ensure!(
            marker.metadata()?.len() <= 4096,
            "Corepack marker exceeds budget"
        );
        let v: serde_json::Value = serde_json::from_slice(&fs::read(marker)?)?;
        ensure!(
            v["locator"]["name"] == "yarn"
                && v["locator"]["reference"]
                    .as_str()
                    .and_then(|s| s.split('+').next())
                    == Some(name)
                && v["bin"] == serde_json::json!(["yarn", "yarnpkg"]),
            "unrecognized manager identity"
        );
        let expected = v["hash"]
            .as_str()
            .and_then(|s| s.strip_prefix("sha512."))
            .context("unknown manager hash")?;
        let length = payload.metadata()?.len();
        bytes = bytes.checked_add(length).context("payload size overflow")?;
        ensure!(
            bytes <= 64 * 1024 * 1024,
            "Corepack verification exceeds content budget"
        );
        let mut file = fs::File::open(&payload)?.take(length + 1);
        let mut read = 0u64;
        let mut hash = Sha512::new();
        let mut buf = [0; 65536];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            read += n as u64;
            ensure!(read <= length, "Corepack payload grew during verification");
            hash.update(&buf[..n]);
        }
        ensure!(
            crate::digest_encoding::hex_digest(hash.finalize()) == expected,
            "manager payload differs from Corepack marker"
        );
        proof.configuration.push(format!("{name} {expected}"));
    }
    Ok(root)
}
