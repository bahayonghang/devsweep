//! Reviewed owner commands. Every consumer uses the same intent, scope and argv.
use super::{Ecosystem, RiskLevel, RuleDoc, RuleScope};

pub(crate) struct OwnerCommand {
    pub doc: RuleDoc,
    pub program: &'static str,
    pub args: &'static [&'static str],
    pub zh: &'static str,
}

const fn owner(
    id: &'static str,
    ecosystem: Ecosystem,
    program: &'static str,
    args: &'static [&'static str],
    summary: &'static str,
    zh: &'static str,
) -> OwnerCommand {
    OwnerCommand {
        doc: RuleDoc {
            id,
            ecosystem,
            scope: RuleScope::Global,
            risk: RiskLevel::Medium,
            action: if args.is_empty() {
                "inspect only"
            } else {
                "official command"
            },
            summary,
        },
        program,
        args,
        zh,
    }
}

pub(crate) const OWNER_COMMANDS: &[OwnerCommand] = &[
    owner(
        "conda.tarballs",
        Ecosystem::Python,
        "conda",
        &["clean", "--tarballs", "--yes"],
        "Remove reviewed package archives in a single conda package cache. Environments and unpacked packages are kept.",
        "清除单个 conda 包缓存中已审阅的归档，保留环境和解包目录。",
    ),
    owner(
        "poetry.pypi",
        Ecosystem::Python,
        "poetry",
        &["cache", "clear", "PyPI", "--all", "--no-interaction"],
        "Clear the named PyPI repository cache. Other repositories and virtual environments are kept.",
        "清理名为 PyPI 的仓库缓存，保留其他仓库和虚拟环境。",
    ),
    owner(
        "nuget.http",
        Ecosystem::Generic,
        "dotnet",
        &["nuget", "locals", "http-cache", "--clear"],
        "Clear the NuGet HTTP cache. Packages may be downloaded again.",
        "清理 NuGet HTTP 缓存，下次使用时可能重新下载包。",
    ),
    owner(
        "nuget.temp",
        Ecosystem::Generic,
        "dotnet",
        &["nuget", "locals", "temp", "--clear"],
        "Clear the NuGet scratch directory. Global packages are kept.",
        "清理 NuGet 临时目录，保留全局包。",
    ),
    owner(
        "deno.cache.inspect",
        Ecosystem::Generic,
        "deno",
        &[],
        "Inspect the Deno directory. Keep origin storage and runtime payloads.",
        "检查 Deno 目录，保留源站存储和运行时文件。",
    ),
    owner(
        "mise.cache.clear",
        Ecosystem::Generic,
        "mise",
        &["cache", "clear"],
        "Clear the verified mise cache, environment cache and task artifact caches.",
        "清理已核实的 mise 缓存、环境缓存和任务产物缓存。",
    ),
    owner(
        "corepack.cache.clean",
        Ecosystem::Node,
        "corepack",
        &["cache", "clean"],
        "Clear the verified Corepack v1 download cache. Keep installation and configuration files.",
        "清理已验证的 Corepack v1 下载缓存，保留安装和配置文件。",
    ),
];

pub(crate) fn owner_command(id: &str) -> Option<&'static OwnerCommand> {
    OWNER_COMMANDS.iter().find(|rule| rule.doc.id == id)
}
