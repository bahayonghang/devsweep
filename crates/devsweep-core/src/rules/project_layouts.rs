//! Bounded recognition of tool-produced project metadata. All probes are reads.
use std::{
    fs::{self, File},
    io::Read,
    path::{Component, Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;

use super::GeneratedProjectRule;
use crate::{
    filesystem::{
        PathSafety, SystemPathReparseProbe, inspect_path_no_follow, normalize_absolute_path,
    },
    presentation_settings::PresentationLanguageTag,
};

mod terragrunt;
#[cfg(test)]
pub(super) mod tests;
mod zig;

#[derive(Clone, Copy)]
enum Layout {
    Dart,
    ZigCache,
    ZigInstall,
    Terragrunt,
    Expo,
    Android,
    Swift,
    Composer,
}
impl Layout {
    fn for_rule(id: &str) -> Option<Self> {
        Some(match id {
            "dart.tool" => Self::Dart,
            "zig.cache" => Self::ZigCache,
            "zig.out" => Self::ZigInstall,
            "terragrunt.cache" => Self::Terragrunt,
            "node.expo" => Self::Expo,
            "android.cxx" => Self::Android,
            "swift.build" => Self::Swift,
            "composer.vendor" => Self::Composer,
            _ => return None,
        })
    }
}

pub(crate) fn has_tool_layout(id: &str) -> bool {
    Layout::for_rule(id).is_some()
}

/// Evidence and rebuild costs shared by the shipped catalogue and Clean review.
pub fn project_artifact_note(id: &str, language: PresentationLanguageTag) -> Option<&'static str> {
    let (en, zh) = match Layout::for_rule(id)? {
        Layout::Dart => (
            "Pub's package_config.json identifies this package. Run dart pub get to regenerate it.",
            "Pub 的 package_config.json 标明当前包。再次运行 dart pub get 可重建。",
        ),
        Layout::ZigCache => (
            "Zig's cache manifest binds build.zig and a hashed object. The next build recompiles them.",
            "Zig 缓存清单关联 build.zig 与散列对象。下次构建需要重新编译。",
        ),
        Layout::ZigInstall => (
            "Zig's install tree has no complete per-project output manifest. Review its contents manually.",
            "Zig 安装目录缺少本项目的完整输出清单，只供查看。",
        ),
        Layout::Terragrunt => (
            "Terragrunt's download manifest and source version match the configured local module. A new run copies it again.",
            "Terragrunt 下载清单与来源版本均匹配配置的本地模块。再次运行会重新复制。",
        ),
        Layout::Expo => (
            "Expo CLI wrote recent devices to devices.json. Removing it resets local development sessions.",
            "Expo CLI 将近期设备写入 devices.json。清理会重置本地开发会话。",
        ),
        Layout::Android => (
            "CMake metadata binds the Android module, ABI and build directory. Gradle must rebuild native code.",
            "CMake 元数据关联 Android 模块、ABI 与构建目录。Gradle 需重新构建原生代码。",
        ),
        Layout::Swift => (
            "SwiftPM workspace and build manifests identify this package. Swift must rebuild it.",
            "SwiftPM 工作区与构建清单标明本包。下次构建需要重新编译。",
        ),
        Layout::Composer => (
            "Composer's generated autoloaders reference the same loader. Reinstalling dependencies may require network access.",
            "Composer 生成的两个自动加载文件引用同一加载器。重新安装依赖可能需要联网，产生网络开销。",
        ),
    };
    Some(match language {
        PresentationLanguageTag::En => en,
        PresentationLanguageTag::ZhCn => zh,
    })
}

pub(super) fn candidate_file(id: &str, artifact: &Path, file: &Path) -> bool {
    let parent = file.parent();
    match id {
        "zig.cache" => {
            parent == Some(artifact.join("h").as_path())
                && file.extension().is_some_and(|s| s == "txt")
        }
        "android.cxx" => file.file_name().is_some_and(|s| s == "CMakeCache.txt"),
        "terragrunt.cache" => file
            .file_name()
            .is_some_and(|s| s == ".terragrunt-source-version"),
        _ => false,
    }
}

fn paths_equal(observed: &Path, expected: &Path) -> bool {
    // Manifests may contain arbitrary paths, including network shares. Compare
    // their spelling without canonicalizing or opening the observed path.
    !observed.components().any(|c| c == Component::ParentDir)
        && normalize_absolute_path(observed)
            .is_ok_and(|a| normalize_absolute_path(expected).is_ok_and(|b| a == b))
}

/// Recheck each component before reading a bounded, regular evidence file.
fn bytes(path: &Path) -> Option<Vec<u8>> {
    const MAX: u64 = 512 * 1024;
    for dir in path
        .ancestors()
        .skip(1)
        .filter(|p| !p.as_os_str().is_empty())
    {
        let m = fs::symlink_metadata(dir).ok()?;
        if !m.is_dir()
            || inspect_path_no_follow(dir, &m, &SystemPathReparseProbe) != PathSafety::Safe
        {
            return None;
        }
    }
    let m = fs::symlink_metadata(path).ok()?;
    if m.len() > MAX
        || !m.is_file()
        || inspect_path_no_follow(path, &m, &SystemPathReparseProbe) != PathSafety::Safe
    {
        return None;
    }
    let mut contents = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX + 1)
        .read_to_end(&mut contents)
        .ok()?;
    (contents.len() as u64 <= MAX).then_some(contents)
}

fn text(path: &Path) -> Option<String> {
    String::from_utf8(bytes(path)?).ok()
}
fn json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&bytes(path)?).ok()
}
fn hex(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(super) fn verify(root: &Path, rule: &GeneratedProjectRule, files: &[PathBuf]) -> Result<()> {
    let dir = root.join(rule.relative);
    let proved = match Layout::for_rule(rule.id).context("unknown project layout")? {
        Layout::Dart => dart(root, &dir),
        Layout::ZigCache => Some(
            files
                .iter()
                .any(|p| zig::verifies(root, &dir, p) == Some(true)),
        ),
        Layout::ZigInstall => {
            bail!("Zig install output has no complete project-bound installation manifest")
        }
        Layout::Terragrunt => terragrunt::verifies(root, &dir, files),
        Layout::Expo => expo(&dir),
        Layout::Android => {
            Some(!files.is_empty() && files.iter().all(|p| android(root, &dir, p) == Some(true)))
        }
        Layout::Swift => swift(root, &dir),
        Layout::Composer => composer(root, &dir),
    };
    ensure!(
        proved == Some(true),
        "tool-generated metadata does not match this project; retained for inspection"
    );
    Ok(())
}

fn version(s: &str, fields: usize) -> bool {
    s.split('.').count() == fields
        && s.split('.')
            .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
}

fn dart(root: &Path, dir: &Path) -> Option<bool> {
    let manifest = text(&root.join("pubspec.yaml"))?;
    let mut names = manifest
        .lines()
        .filter_map(|l| l.strip_prefix("name:"))
        .map(str::trim);
    let name = names.next()?;
    if names.next().is_some()
        || name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return None;
    }
    let config = json(&dir.join("package_config.json"))?;
    let packages = config["packages"].as_array()?;
    let mut this = packages.iter().filter(|p| p["rootUri"] == "../");
    let p = this.next()?;
    Some(
        config["configVersion"] == 2
            && config["generator"] == "pub"
            && version(config["generatorVersion"].as_str()?, 3)
            && p["name"] == name
            && p["packageUri"] == "lib/"
            && version(p["languageVersion"].as_str()?, 2)
            && this.next().is_none(),
    )
}

fn expo(dir: &Path) -> Option<bool> {
    let value = json(&dir.join("devices.json"))?;
    let devices = value["devices"].as_array()?;
    if devices.is_empty() || devices.len() > 10 || value.as_object()?.len() != 1 {
        return None;
    }
    let mut seen = std::collections::HashSet::new();
    let mut previous = u64::MAX;
    for device in devices {
        let id = device["installationId"].as_str()?;
        let last = device["lastUsed"].as_u64()?;
        let mut parts = id.split('-');
        if device.as_object()?.len() != 2
            || ![8, 4, 4, 4, 12]
                .into_iter()
                .all(|n| parts.next().is_some_and(|p| hex(p, n)))
            || parts.next().is_some()
            || !seen.insert(id)
            || !(1_000_000_000_000..=previous).contains(&last)
        {
            return None;
        }
        previous = last;
    }
    Some(true)
}

pub(super) fn android_module(path: &Path) -> bool {
    text(path).is_some_and(|s| {
        let script = s
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        ["com.android.application", "com.android.library"]
            .iter()
            .any(|id| script.contains(&format!("\"{id}\"")) || script.contains(&format!("'{id}'")))
            && script.contains("externalNativeBuild")
            && script.contains("cmake")
    })
}
fn android(root: &Path, dir: &Path, cache: &Path) -> Option<bool> {
    let build = cache.parent()?;
    let parts: Vec<_> = build.strip_prefix(dir).ok()?.components().collect();
    let [
        Component::Normal(_variant),
        Component::Normal(_hash),
        Component::Normal(abi),
    ] = parts.as_slice()
    else {
        return None;
    };
    let abi = abi.to_str()?;
    let s = text(cache)?;
    let field = |key: &str| s.lines().find_map(|l| l.strip_prefix(key));
    let source = Path::new(field("CMAKE_HOME_DIRECTORY:INTERNAL=")?);
    let cmake_version = format!(
        "{}.{}.{}",
        field("CMAKE_CACHE_MAJOR_VERSION:INTERNAL=")?,
        field("CMAKE_CACHE_MINOR_VERSION:INTERNAL=")?,
        field("CMAKE_CACHE_PATCH_VERSION:INTERNAL=")?
    );
    if !version(&cmake_version, 3) {
        return None;
    }
    let system = text(
        &build
            .join("CMakeFiles")
            .join(cmake_version)
            .join("CMakeSystem.cmake"),
    )?;
    let cpu = match abi {
        "arm64-v8a" => "aarch64",
        "armeabi-v7a" => "armv7-a",
        "x86" => "i686",
        "x86_64" => "x86_64",
        _ => return None,
    };
    let processor = format!("set(CMAKE_SYSTEM_PROCESSOR \"{cpu}\")");
    Some(
        s.starts_with("# This is the CMakeCache file.")
            && system
                .lines()
                .any(|l| l == "set(CMAKE_SYSTEM_NAME \"Android\")")
            && system.lines().any(|l| l == processor)
            && paths_equal(Path::new(field("CMAKE_CACHEFILE_DIR:INTERNAL=")?), build)
            && [
                "ANDROID_ABI:STRING=",
                "ANDROID_ABI:UNINITIALIZED=",
                "CMAKE_ANDROID_ARCH_ABI:STRING=",
            ]
            .iter()
            .any(|key| field(key) == Some(abi))
            && [root.to_owned(), root.join("src/main/cpp")]
                .iter()
                .any(|p| paths_equal(source, p) && bytes(&p.join("CMakeLists.txt")).is_some()),
    )
}

fn swift(root: &Path, dir: &Path) -> Option<bool> {
    let workspace = json(&dir.join("workspace-state.json"))?;
    if workspace["version"].as_u64()? != 7 || !workspace["object"]["dependencies"].is_array() {
        return None;
    }
    for name in ["debug.yaml", "release.yaml"] {
        let Some(s) = text(&dir.join(name)) else {
            continue;
        };
        let mut lines = s.lines();
        if !lines.any(|line| line == "  \"PackageStructure\":") {
            continue;
        }
        if lines.next().map(str::trim) != Some("tool: package-structure-tool") {
            continue;
        }
        let Some(line) = lines.next().and_then(|l| l.trim().strip_prefix("inputs: ")) else {
            continue;
        };
        let paths: Vec<String> = serde_json::from_str(line).ok()?;
        if paths
            .iter()
            .any(|p| paths_equal(Path::new(p), &root.join("Package.swift")))
            && lines
                .next()
                .is_some_and(|l| l.trim() == "outputs: [\"<PackageStructure>\"]")
        {
            return Some(true);
        }
    }
    None
}

fn composer(root: &Path, dir: &Path) -> Option<bool> {
    json(&root.join("composer.json"))?.as_object()?;
    let entry = text(&dir.join("autoload.php"))?;
    let loader = text(&dir.join("composer/autoload_real.php"))?;
    let lines: Vec<_> = entry
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let [.., require, ret] = lines.as_slice() else {
        return None;
    };
    let suffix = ret
        .strip_prefix("return ComposerAutoloaderInit")?
        .strip_suffix("::getLoader();")?;
    Some(
        lines.starts_with(&["<?php", "// autoload.php @generated by Composer"])
            && hex(suffix, 32)
            && *require == "require_once __DIR__ . '/composer/autoload_real.php';"
            && loader.lines().filter(|l| !l.is_empty()).take(3).eq([
                "<?php",
                "// autoload_real.php @generated by Composer",
                &format!("class ComposerAutoloaderInit{suffix}"),
            ])
            && loader
                .lines()
                .any(|l| l.trim() == "public static function getLoader()"),
    )
}
