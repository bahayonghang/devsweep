# Steam uninstall handoff

Tested Windows UI commit `cb4e049cfc2164dce64c47b475b0590ab450f815`. The native GPUI receipt opened the production Software review bar on a non-input Windows desktop. The session used a private executor, a current-user ARP fixture named Orbit Fixture and the exact key `Steam App 424242`.

The confirmation button was clicked in all four windows. Light captures show the reviewed identity and confirmation control before the click. Dark captures show the waiting state after the click. The receipt window holds queued work, so these interactions cannot start Steam. The separate Session test completes the worker against its fake executor and checks that a removed game has no leftover action.

| Language | Theme | Captured state | Screenshot |
| --- | --- | --- | --- |
| English | Light | Review and confirm | [en-light.png](en-light.png) |
| English | Dark | Confirmed, waiting for the exact Windows registration | [en-dark.png](en-dark.png) |
| 中文 | 浅色 | 审阅并确认交给 Steam | [zh-light.png](zh-light.png) |
| 中文 | 深色 | 确认后等待 Windows 登记变化 | [zh-dark.png](zh-dark.png) |

## CLI and core acceptance

- A temporary private HKCU tree contained an exact game, an unrelated executable registered as the default protocol handler and arbitrary vendor command text. A standalone Windows process mapped HKCU to the fixture and ran the production CLI entry point. No product option was added for selecting a registry root.
- An unregistered client produced `steam_client_unregistered`. An unsigned local file named steam.exe produced `steam_client_unverified`. Registering the machine's signed Steam binary as read-only evidence made AppID 4294967295 selectable. The shipped CLI built the saved plan with exit 0. The isolated CLI previewed it in English and Chinese with exit 0 and matching locale-neutral JSON. Omitting confirmation from the shipped uninstall command returned exit 2. After substituting the unsigned executable, the confirmed isolated uninstall returned exit 6 and `invalid_software_selection`. The audit contained zero dispatch events.
- Core tests dispatch to a private fake client, check that its only argument is `steam://uninstall/42`, and read the durable dispatch-start record before accepting it. Cases cover canonicalization of leading zeros, both AppID bounds, invalid digits, protected entries, machine scope, client and game replacement, cancellation, 300 two-second waits, unreadable/conflicting registrations and read-only recovery of the same interrupted request. No real Steam uninstall was dispatched.
- At `caf654c19d28b8b3f05c4877f20fa9defa50792b`, directory discovery also omits a game's local application-data name matches outside the Steam library. The core execution test independently checks that a removed game receipt has no directory-move authority.
- The shared file binding was retested on Windows with the Software group. At each child, the parent was already held against rename. The final handle supplied the file bytes for hashing and bounded reads. [Physical path binding regressions](../14/README.md#windows-physical-path-binding)
