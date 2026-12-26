# Inventory

Disk-capacity observation is `analyze scan`. The old root `inventory` is
rejected (exit 2). This command never creates cleanup targets, and its output
cannot be passed to `clean` as a plan.

```powershell
devsweep analyze scan --root PATH
```

Use `--format json` when another tool needs the report, and optional create-new
`--output`:

```powershell
devsweep analyze scan --root C:\code --format json --output analyze.json
```

`analyze largest` and `analyze compare` accept either the saved JSON report
or its `data` snapshot. If a snapshot field or the report's `command`,
`schema_version` or `data` appears twice, the reader returns `invalid_snapshot`
instead of choosing one value. Export a fresh report rather than editing it.

Installed-software listing is a different mode: [`software inventory`](/guide/software).

## What the report means

Analyze walks one root and emits a versioned snapshot of nodes, accounted size,
and warnings. A size may be verified, a partial lower bound, or unknown; do not
treat a lower bound as an exact capacity figure. The document has no cleanup
intent and no executable action.

Use [scan](/guide/scan) (`clean scan`) when you want to discover candidates
according to DevSweep's cleanup rules. Use Analyze when the goal is observation
only.

## Desktop: preview a Recycle Bin move

In Analyze, check the items and choose **Preview Recycle Bin move**, or press
Enter on a file row. With nothing checked, Enter on a file selects that file.
Enter on a folder opens it. Moving focus leaves the checks alone.

Keep browsing while the background check runs. Review the accepted IDs and
each refusal before using the separate confirmation button. If every item is
refused, there is nothing to confirm. Pressing Enter on a row never confirms.
Changing the selection, replacing the snapshot, leaving the review or waiting
30 minutes invalidates the preview.

Confirmation checks the paths and Clean ownership again. Only accepted items
can move. Cancel cannot undo a move already sent to the Recycle Bin. Wait for
the result before exiting. If the result is unknown, inspect the Recycle Bin
and rescan before trying again.
