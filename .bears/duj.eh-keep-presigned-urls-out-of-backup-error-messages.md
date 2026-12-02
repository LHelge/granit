---
id: duj.eh
title: Keep presigned URLs out of backup error messages
status: done
priority: P1
created: "2026-12-02T20:16:06.078652291Z"
updated: "2026-12-02T20:39:27.096893251Z"
tags:
  - backend
attempts: 1
---

## Summary
`granit-core/src/backup/mod.rs:79-83` turns a `reqwest::Error` into `BackupError::Http(err.to_string())`. reqwest's `Display` appends the request URL, so a failed upload or download (`backup/client.rs:168,191`) puts the presigned S3 URL, with `X-Amz-Credential` and `X-Amz-Signature`, into the error. The app draws that text in the backup settings (`settings/backup.rs:216,230`), the disaster-restore dialog (`disaster_restore.rs:83`) and the sidebar notice (`workspace.rs:1080`).

## Acceptance Criteria
- [ ] The conversion strips the URL (`err.without_url()`) before the error is stored, for every request the backup client makes.
- [ ] A test fails a request to a loopback listener with a URL carrying a query string and asserts the error's text holds neither the query nor the host path.
- [ ] The comments in `granit-app/src/backup_ops.rs:183-185` that work around this ("not logged because…") are removed or corrected, and the error may be logged again if that was the only reason.

## Implementation Notes
- Keep `Http(String)` for now; the "typed sources for BackupError" task changes the variant.
- Check `granit-core/src/updater/` and `agent/tools/web.rs` for the same pattern: no credential is in those URLs today (the agent reviewer checked: keys go in headers), so no change there, but say so in the commit body.