# Feature Matrix

Legend: `P0` initial foundation, `P1` next milestone, `P2` later, `Research` requires design/verification. Nothing here means implemented.

| Feature | Windows | Linux | Priority | Notes |
|---|---|---|---|---|
| Temporary-file scan | Yes | Yes | P0 | Allow-listed targets only |
| Temporary-file cleanup | Yes | Yes | P0 | Preview, confirmation, revalidation |
| Cleanup history | Yes | Yes | P0 | Privacy-minimal metadata |
| CPU monitoring | Yes | Yes | P0 | Platform adapter |
| Memory monitoring | Yes | Yes | P0 | Different OS metric semantics |
| Disk usage monitoring | Yes | Yes | P0 | Per-volume |
| Process list/basic metrics | Yes | Yes | P1 | Permission-limited fields |
| Storage analyzer | Yes | Yes | P1 | Respect filesystem boundaries |
| Recycle bin/trash cleanup | Research | Research | P1 | Use platform-supported APIs |
| Browser cache cleanup | Research | Research | P1 | Browser must be closed; never remove profiles |
| App-specific cache cleanup | Research | Research | P1 | Per-app rules and version tests |
| Application uninstaller & file leftovers | Supported | N/A | P1 | Win32, MSI/UserData, Microsoft Store/AppX, Force Removal, and scoped preview-first per-app registry leftover removal |
| Windows standby-list operation | Supported | N/A | P2 | Full WinMemoryCleaner parity: Modified, Standby, Low-Priority Standby, System Cache, Combined List, Registry Cache, Modified File Cache |
| Windows working-set trim | Supported | N/A | P2 | Enabled by default (`MemoryEmptyWorkingSets` when exclusions empty; per-process `EmptyWorkingSet` when exclusions set) |
| Linux drop-caches operation | N/A | Unsupported | P2 | Explicitly unsupported; do not discard kernel caches automatically |
| Startup app management | Research | Research | P2 | No automatic disabling |
| Service management | Research | Research | P2 | High risk; defer |
| Scheduled cleanup | Yes | Yes | P2 | User-configured and opt-in |
| Tray integration | Yes | Yes | P2 | Must be low overhead |
| CLI/headless mode | Yes | Yes | P2 | Reuse same application services |

## Release gates
A feature may be marked "Supported" only after:
- implementation exists for the named OS/version/architecture;
- positive and negative tests pass;
- permission and unsupported cases are tested;
- operation is documented;
- user-facing description is accurate;
- packaged build is verified.
