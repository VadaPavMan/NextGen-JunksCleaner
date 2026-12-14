# Security and Safety Policy

## 1. Core safety promise
JunksCleaner must not destroy user data or change system configuration without clear user intent. The safest implementation is the default.

## 2. Cleanup threat model
Threats include path traversal, symlink/reparse-point escapes, time-of-check/time-of-use races, malicious filenames, hard links, mount-point traversal, concurrent file replacement, locked files, permission changes, and incorrect cleanup rules.

## 3. Mandatory deletion safeguards
- Use a strict allow-list of known cleanup roots and file patterns.
- Never accept arbitrary deletion paths from the UI or external input.
- Normalize and validate paths against approved roots.
- Reject root directories, home directories, profile roots, drive roots, and ambiguous paths.
- Do not follow symlinks, Windows reparse points, or mount boundaries by default.
- Revalidate each item immediately before deletion.
- Prefer handle-based operations and OS APIs that reduce TOCTOU exposure.
- Do not recursively delete a directory just because its name resembles a cache/temp folder.
- Exclude active application databases, browser profiles, cookies, sessions, credentials, downloads, and user documents.
- Skip files in use rather than force-killing their owning process.
- Do not silently change permissions to force deletion.
- Provide dry-run/preview and explicit confirmation.
- Record skipped and failed items without exposing sensitive contents.

## 4. Memory operations
- No "free all RAM" claims.
- Do not terminate processes to free memory.
- Do not alter process priority or kill services as a cleaning shortcut.
- Document exact operation and expected side effects.
- Require explicit opt-in for advanced operations.
- Measure before/after using clearly named metrics.
- Never imply cache reclamation is equivalent to improved performance.

## 5. Privileges
- On Windows, the desktop application requests UAC Administrator elevation at startup (`ShellExecuteExW("runas")`) per [ADR-0005](DECISIONS.md) so memory-list, cache, working-set, and HKLM operations run without repeated per-action UAC prompts; if UAC is declined (or `--no-elevate` is passed), the GUI falls back gracefully to Standard User mode and uses the scoped native helper (`jc_mem_helper.exe`) with user-readable ACLs if elevation is later requested. On Linux, run the GUI unprivileged by default.
- Do not store credentials.
- If a privileged helper is used, enforce strict allow-listed CLI arguments, explicit user ACL readability on IPC temp artifacts, and input validation.

## 6. Native boundary
- Validate pointers, lengths, enum values, flags, and structure sizes.
- Use fixed-width integer types.
- Catch all native panics (`ffi_guard` / `catch_unwind`) before crossing C ABI.
- Never expose raw internal pointers without a documented lifetime.
- Avoid unsafe deserialization and shell command construction.
- Do not execute commands assembled from user-controlled strings.

## 7. Privacy
- No telemetry by default.
- Do not upload filenames, paths, process lists, or system inventory.
- Logs should avoid sensitive paths where possible and support redaction.
- Configuration and logs stay local unless the user explicitly exports them.
- Document all data written by the app.

## 8. Supply chain
- Pin dependencies.
- Review licenses and known vulnerabilities.
- Build release artifacts in CI from tagged source.
- Publish SHA-256 checksums.
- Sign Windows artifacts when feasible.
- Protect release workflow permissions and secrets.
- Do not bundle opaque binaries.

## 9. Security tests
Test path traversal, symlink escape, reparse points, mount boundary, malformed names, Unicode names, permission denied, locked files, race conditions, empty paths, root paths, and cancellation.


## 3A. Disk Space Analysis, Deep Cleanup & User-Selected Deletion Policy (ADR-0006)
While legacy Quick Junk Cleanup (`jc_scan_cleanup_targets` / `jc_execute_cleanup`) remains restricted strictly to allow-listed temporary roots, owner-approved **ADR-0006** governs the Disk Space suite:

1. **Deep Cleanup (Multi-Target Junk Remover):**
   - Only targets registered in the native target catalog (`user_temp`, `system_temp`, `win_update_cache`, `wer_reports`, `memory_dumps`, `thumb_cache`, `shader_cache`, `browser_cache`, `recycle_bin`) are eligible.
   - Browser cache targets clean **only** cache subdirectories (`Cache`, `Cache_Data`, `Code Cache`, `GPUCache`, `cache2`) and **never** credentials, cookies, bookmarks, history, or extensions; active running browsers are skipped.
   - `recycle_bin` / Trash cleanup is opt-in (`default_enabled = false`) and requires explicit selection and confirmation.

2. **Large File & Duplicate Cleanup:**
   - May scan fixed local drives or user-selected directories, skipping symlinks/junctions/reparse points and protected OS/program paths by default.
   - Scanning NEVER modifies or deletes files.
   - Every item requires explicit user selection and confirmation (`ConfirmationRequiredError` enforced in the Python service layer).
   - Duplicate groups enforce keeping at least one copy by default unless explicitly overridden.
   - Confirmed deletions move user-selected files to **OS Recycle Bin / FreeDesktop Trash** by default (`JC_DELETE_MODE_TRASH`), with permanent deletion (`JC_DELETE_MODE_PERMANENT`) available only when explicitly selected.

3. **Immutable Execution-Time Path Protection (`is_protected_system_path`):**
   - Before deleting or moving any path, the native Rust core unconditionally rejects:
     - symlinks, NTFS junctions, and Windows reparse points;
     - drive roots, filesystem `/`, and user profile home roots themselves;
     - Windows OS/program internals (`%SystemRoot%` / `C:\Windows`, `Program Files`, `Program Files (x86)`, `System Volume Information`, `$Recycle.Bin`, `Recovery`, `Boot`, `EFI`, `pagefile.sys`, `hiberfil.sys`, `swapfile.sys`, `NTUSER.DAT`, `UsrClass.dat`, `%LOCALAPPDATA%\Packages`, `%LOCALAPPDATA%\Microsoft\Windows`);
     - Linux OS directories (`/bin`, `/sbin`, `/lib*`, `/usr`, `/etc`, `/boot`, `/dev`, `/proc`, `/sys`, `/run`, `/snap`, `/var/lib`, `/lost+found`);
     - locked/in-use files and files modified after scan when expected size/mtime TOCTOU guards are set.
   - Hardlinks sharing identical `(volume_serial, file_index)` / `(st_dev, st_ino)` are filtered during duplicate detection so they cannot cause false-positive deletion or broken system hardlinks.
