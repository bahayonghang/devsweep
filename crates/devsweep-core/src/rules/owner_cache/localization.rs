//! Human presentation of provider scope refusals. Machine reports keep the probe detail.
use crate::presentation_settings::PresentationLanguageTag;

/// Localized scope detail for the reviewed owner-command rules.
pub fn owner_coverage_detail<'a>(
    id: &str,
    detail: &'a str,
    language: PresentationLanguageTag,
) -> Option<&'a str> {
    super::super::owner_command(id)?;
    if language == PresentationLanguageTag::En {
        return Some(detail);
    }
    Some(match detail {
        "provider evaluated" => "已核实命令及其全部作用目录。",
        "optional tool or cache is absent" => "未发现此工具或缓存。",
        "verified cache contains no eligible entries" => "已检查缓存，没有符合条件的条目。",
        "provider version outside the reviewed release" | "unexpected conda info version" => {
            "工具版本不在已验证的范围内。"
        }
        "Deno clean includes origin storage and runtime payloads" => {
            "整根清理会移除源站存储和运行时文件，仅记录覆盖。"
        }
        "unknown Deno info layout"
        | "Deno directory missing"
        | "unknown Deno storage layout"
        | "Deno configuration and reported root disagree"
        | "unknown Deno cache layout" => "Deno 的配置、实际根或存储布局未经核实，仅记录覆盖。",
        "conda affects multiple or unknown package directories"
        | "conda dry-run touches an unreviewed root"
        | "conda archive root outside reviewed layout"
        | "conda dry-run is empty or reaches multiple roots" => {
            "conda 会触及多个或未经审阅的包缓存目录。"
        }
        "conda package directories unavailable"
        | "invalid conda package directory"
        | "conda dry-run root list missing" => "无法确认 conda 的全部包缓存目录。",
        "incomplete conda archive dry-run"
        | "conda archive sizes missing"
        | "invalid conda archive list"
        | "unexpected conda size footprint"
        | "empty or incomplete conda archive list"
        | "invalid conda archive"
        | "unexpected conda archive name"
        | "conda archive identity or size changed"
        | "archive size overflow"
        | "conda archive sizes disagree" => "conda 预演无法核实每个归档的名称、类型或大小。",
        "named PyPI repository unavailable" => "未找到独立的 PyPI 仓库缓存。",
        "SDK first-use initialization is incomplete" => "此 .NET SDK 尚未完成首次初始化。",
        "SDK root unavailable"
        | "reviewed .NET SDK assembly unavailable"
        | "delegated .NET host configuration is unsupported" => {
            "无法绑定本机 .NET SDK 的入口和程序集。"
        }
        "NuGet user unavailable"
        | "custom NuGet temporary root unsupported"
        | "unexpected NuGet cache response"
        | "NuGet cache outside reviewed layout"
        | "unknown NuGet sibling cache" => "无法核实 NuGet 的命名缓存目录及其边界。",
        "mise task cache outside reviewed cache" => "mise 任务缓存位于审阅范围之外。",
        "mise cache root is not explicitly configured"
        | "mise roots are not explicitly configured"
        | "mise state roots unverified; migration cannot be excluded"
        | "unverified mise state directory"
        | "mise data root unavailable"
        | "mise configuration root unavailable" => {
            "mise 的缓存、状态、数据或配置目录未能全部核实。"
        }
        "mise incomplete-install migration is pending"
        | "mise configuration migration is pending or unknown" => {
            "mise 启动时可能迁移安装状态或配置，已跳过查询。"
        }
        "Corepack cache is empty or contains an unverified manager layout"
        | "empty or oversized Corepack cache"
        | "invalid manager version"
        | "unknown cached manager version"
        | "unexpected files in cached manager" => "Corepack 缓存含未经验证的包管理器布局或文件。",
        "redirected or invalid Corepack file"
        | "unrecognized manager identity"
        | "unknown manager hash"
        | "manager payload differs from Corepack marker"
        | "Corepack payload grew during verification" => {
            "Corepack 文件与已登记的管理器身份或内容摘要不符。"
        }
        "Corepack marker exceeds budget"
        | "Corepack verification exceeds content budget"
        | "payload size overflow"
        | "provider layout exceeds inspection budget"
        | "cache exceeds complete layout inspection budget" => "缓存超出完整核验的预算。",
        "unknown Corepack entrypoint; a fixed corepack/dist/corepack.js package is required"
        | "redirected Corepack package entry"
        | "custom Corepack launcher is unsupported"
        | "unknown Corepack entry script"
        | "Node delegation or external compile cache is unsupported"
        | "Node unavailable"
        | "native Node interpreter unavailable" => {
            "无法绑定原生 Node、固定的 Corepack 包入口及其实现文件。"
        }
        "entry has no installation directory"
        | "custom provider shim is unsupported"
        | "fixed provider support file unavailable"
        | "custom provider wrapper is unsupported"
        | "unknown Python install layout"
        | "unknown Python provider layout"
        | "unknown Python installation root"
        | "custom Python wrapper is unsupported"
        | "unknown Python module installation layout"
        | "Python interpreter is unavailable"
        | "shared Python package configuration is unsupported"
        | "base interpreter unavailable" => {
            "无法绑定工具安装、解释器或固定入口。自定义包装不具备执行权限。"
        }
        "user home unavailable"
        | "ambiguous provider path"
        | "relative or escaping provider path"
        | "cache outside reviewed current-user layout"
        | "relative or escaping retained root" => "有效路径未落在已审阅的当前用户缓存内。",
        "redirected retained or cache path"
        | "cache has an unreadable or redirected ancestor"
        | "unexpected cache entry or redirect" => {
            "缓存或相关路径不可读，或包含链接、联接点等重定向。"
        }
        "cache overlaps retained installation, configuration or data" => {
            "缓存与应保留的安装、配置或数据目录重叠。"
        }
        _ => "无法读取或验证本地路径及只读查询结果。",
    })
}
