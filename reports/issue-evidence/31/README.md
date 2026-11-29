# Sustained CPU on Windows

The process collector and both native views were tested on `codex/issue-31` at `7117461bc51337621b970dd760af2f35f7e6552b`, including implementation `cbe064687194e493c89dd0bcfa873043f04168fd`.

| Language and theme | Main Status table | Notification panel |
| --- | --- | --- |
| English, light | [Main table](en-light.png) | [Panel](en-light-popup.png) |
| English, dark | [Main table](en-dark-page.png) | [Panel](en-dark.png) |
| Chinese, light | [Main table](zh-light-page.png) | [Panel](zh-light.png) |
| Chinese, dark | [Main table](zh-dark.png) | [Panel](zh-dark-popup.png) |

Four Windows runs scrolled the 1462 × 1041 Status window to the process table, opened the 510 × 695 panel using the native notification receiver, then closed the panel through the same receiver. The controlled observation showed Render Worker.exe at 94% of one logical core for 20 seconds in both views. The notification event and the sample were fixture inputs. Both windows rendered and responded through the native application.

The real CLI separately sampled a task-owned busy process. NDJSON first reported no sustained timestamp, then reported the beginning of its sustained run at 9,827 basis points. Four out-of-range threshold and duration values returned exit 2. A real single snapshot returned 100 process rows with null timestamps. In two owned Windows consoles the real live process output showed the sustained start in English and Chinese. Targeted Ctrl+Break stopped each live sampler with exit 0.

`pair_delta_skips_reset_and_zero_window` and `sustained_cpu_survives_ranking_and_resets_for_missing_low_reused_and_sleeping_processes` cover the process creation identity, missing samples, counter resets, a drop below threshold, long sampling gaps and ranking truncation. The Session test `sustained_cpu_lasts_until_the_last_status_subscriber_closes` retained the shared sample when one view closed, cleared the marker when both closed, and checked the reopened view.

Both CLI references matched the exact clap manifest. `just ci`, `just gpui` and the Node 22.23.5 bilingual documentation build passed.
