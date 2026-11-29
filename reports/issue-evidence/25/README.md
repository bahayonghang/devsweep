# Software inventory and literal search

Tested commit `fbfc605c7bd9de7d44eddb691eb8973de07115ab`. Three disposable ARP registrations had display names containing Copper, Studio or both. Windows enumerated each registration through two distinct registry views. The native window used the six-entry inventory saved from the real CLI handler with an isolated current-user registry.

| Windows interaction | English | 简体中文 |
| --- | --- | --- |
| Clicked the search field and typed `studio copper`. Both registrations of `DsvFixture Copper [Studio]?*.` remained, with the counter showing 2 of 6. | [Light](en-light.png) · [Dark](en-dark.png) | [浅色](zh-light.png) · [深色](zh-dark.png) |

| Acceptance | Evidence |
| --- | --- |
| Literal terms | Nine CLI queries each ran with English, Chinese and JSON output. Reversing the two terms produced the same two IDs. Each of `*`, `?`, `[` and `.` matched only the punctuated name. `cop*` and an absent term yielded no rows. All 27 invocations exited 0. The desktop regression independently compared filtered IDs with the shared inventory predicate in both languages. |
| MSIX diagnostics and selection | `live_package_manifest_controls_inventory_diagnostics_and_revalidation` used manifests on disk. A verified external-content package was hidden and counted in the source diagnostic. An unreadable manifest retained a read-only row. Existing system, dependency, health and removal restrictions still applied to ordinary packages. |
| Execution revalidation | `old_msix_preview_loses_dispatch_authority_for_sparse_or_unreadable_manifest` tested both forms of drift with a recording executor. Neither case could dispatch using the saved preview. |
| Gates | `just ci` passed 997 tests. `just gpui` passed 270 binary tests and four example tests, plus the release build. The four native captures explicitly ran the opt-in window fixture. The bilingual clap-manifest comparison and Node 22 documentation build passed. |
