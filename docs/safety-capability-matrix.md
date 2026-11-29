# Safety and capability matrix

This matrix describes the shipped five-mode Windows product. It is not a
roadmap. Rejected actions stay rejected.

| Capability | Surface | Authority | Result | Notes |
| --- | --- | --- | --- | --- |
| Clean scan | CLI / TUI / Desktop | Observation only | Plan candidates + health | Dry-run by default. JSON is not executable. |
| Downloads installer review (C5) | Explicit CLI or desktop Clean scope | Known folder, idle direct MSI, bound file identity and both timestamps at least 14 days old | Unchecked candidates for the saved-plan and Recycle Bin workflow | Global and All omit personal Downloads. Recycle Bin emptying remains outside DevSweep. |
| Clean plan / preview | CLI / TUI / Desktop | Saved v2 plan + live digest | Digest, no side effects | Inspect-only rows cannot be selected. |
| Clean execute | CLI / TUI / Desktop | Plan + digest + `--confirm` | Trash or trusted command | Permanent delete is disabled. Recycle Bin emptying is outside DevSweep. |
| Owner cache commands | Clean global scan, plan, preview and execute | Live provider, configuration and reviewed footprint | Conda tarballs, Poetry PyPI, distinct NuGet HTTP/temp, verified mise and Corepack caches | Deno mixed storage is coverage only. See [owner command footprints](reference/rules.md#owner-commands-and-their-footprints). |
| Software inventory | CLI / TUI / Desktop | Read-only tagged inventory | Partial/available sources | Ordinary ARP opens Installed apps. Machine and managed MSI require manual management. Last-used is unknown. |
| Software uninstall | CLI / Desktop (TUI for MSIX) | Exact current-user MSIX or verified current-user unmanaged MSI, live digest and confirmation | Refusal before dispatch or one audited result | MSI waits up to ten minutes for Installer idle, then rechecks registration, eligibility and the tool. Timeout, cancel or unknown state prevents dispatch. A dispatched 1618 is recorded once as failure. |
| Steam handoff (only vendor adapter) | CLI / Desktop | Current-user ARP hive/view/subkey, AppID 1–4294967295, guarded local client identity/content and verified Valve Authenticode publisher | Every 2 seconds for at most 10 minutes: absent → removed, present → still present, unreadable/conflicting → unknown | Pass the numeric uninstall URI as one argument to the verified client. Recovery rechecks the exact entry. Game directories have no leftover authority. |
| Software update check | CLI / TUI / Desktop | Read-only `winget upgrade --disable-interactivity` through `ProcessRunner` | Rows or `unavailable` + stable reason | No agreement flag, no upgrade run. Unknown output is never an empty success. |
| Software package updates | CLI / Desktop for V1 and V2, TUI for a single V1 package | Saved plan, live digest and confirmation. V2 also binds package order and rechecks the provider, source and version for each item. | One outcome per package. V2 groups the individual operation IDs under one batch ID in History. | Initial drift blocks all dispatch. Late drift skips one. Current installer finishes before cancellation. An unavailable journal stops further dispatch. V1 remains readable and executable. |
| Software startup toggle | CLI / TUI / Desktop | Current-user entry, live preview digest and explicit confirmation | Re-read state + Software audit record | Writes only the current-user `Explorer\StartupApproved` value. HKLM rows are view-only. No entry is deleted. |
| Software leftover move | CLI / TUI / Desktop | Succeeded uninstall audit + leftover plan digest + confirm | Moved to the Recycle Bin + audit record | Name matches start unselected. Review shows protected paths, saved games, virtual disks, Steam libraries and incomplete checks as read-only. Recheck exclusions before each move. |
| Optimize list / preview | CLI / TUI / Desktop | Closed eight-id catalogue | Digest for executable ids | Guidance cannot be planned. |
| Local Windows update status | CLI / Desktop | Read-only cached WUA search and local reboot indicators | Counts or explicit evidence gaps | Online search and agent upgrades disabled. No download, installation, execution plan or audit mutation. |
| Optimize DNS flush | CLI / TUI / Desktop | `dns.flush` digest + confirm | Succeeded / failed / unknown | Native System32 `ipconfig /flushdns` only. |
| Optimize Settings launch | CLI / TUI / Desktop | Frozen URI + digest + confirm | **Launched**, not completed | Storage / Search / Energy only. OS Settings lifetime is not a DevSweep total. |
| Communication app web caches | Clean CLI / Desktop | Verified default installation, idle owner, saved plan, live digest and confirmation | Recycle Bin | Five product groups start unchecked. [Product layouts and retained data](reference/rules.md#windows-communication-app-web-caches) |
| JetBrains IDE caches | Clean CLI / Desktop | Windows default product and version, all IDEs idle, retained data verified at preview and dispatch | Recycle Bin | Separate unchecked `caches` and `index` leaves. The cross-platform vendor root stays inspect-only. [Rule and process scope](reference/rules.md#windows-jetbrains-ide-caches) |
| Stable browser caches | Clean CLI / Desktop | Registered current-user profiles, idle owner, live preview and confirmation | Recycle Bin | Brave, Vivaldi, Opera and GX start unchecked. [Default roots and retained data](reference/rules.md#stable-windows-browser-caches) |
| Analyze scan | CLI / TUI / Desktop | Read-only walker | Snapshot, never a cleanup plan | 250,000-node / 256 MiB accounted cap, two workers. Read-only by default. |
| Analyze overview | CLI / Desktop | Current-user locations, registered package cache roots and read-only Recycle Bin query | Measured bytes, lower bounds or unknown | Home excludes AppData. Nested observations are non-additive. Opening a Clean destination starts a fresh review. |
| Analyze reveal | CLI / TUI / Desktop | Retained snapshot + node id | Explorer window | `explorer.exe` with argv `["/select,", path]` through `ProcessRunner`. The UI sends ids, never a path. |
| Analyze → Recycle Bin | CLI / TUI / Desktop | Retained snapshot + node ids + core-built `analyze.trash` plan digest + second confirmation | Moved to the Recycle Bin + Clean audit record | System locations, volume roots, the profile root, the analysis root, protected paths, reparse points, changed nodes, verified Clean footprints and their selected ancestors are view only. Plan, preview and confirmation recheck Clean ownership. No permanent delete. |
| Status snapshot / live | CLI / TUI / Desktop | Read-only collectors | Available / partial / unsupported | GPU, VRAM, thermal, fan, SMART, physical-disk activity are unsupported. |
| History / Protection / Rules | CLI / TUI / Desktop | Inspect or explicit protect mutation | Redacted history | Unknown audit versions are preserved, not replayed. |
| Docker cleanup | None | Rejected | Absent | Not an MVP command. |
| Cargo home cleanup | Clean inspect-only | No cleanup action | Inspect | Credentials, `bin`, and registry internals are never targets. |
| Elevation / UAC | None | `asInvoker` | No consent UI | Machine MSI and protected products stay inventory/manual. |
| Compatibility aliases | None | Rejected | Exit 2 | `tui`, `scan`, `inventory`, `protect`, `rules` are unknown. |

Provenance relative to other public cleanup tools is recorded in
[`docs/provenance.md`](provenance.md). Rollback is the last accepted local
release; this matrix is not a publishing or signing checklist.
