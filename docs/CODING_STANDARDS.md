# Coding Standards

## General
- Prefer simple, explicit, testable code.
- Avoid premature abstraction and giant classes.
- Keep functions focused and error paths visible.
- Document non-obvious platform behaviour.
- Use descriptive names; avoid ambiguous abbreviations.
- No dead code, commented-out implementation blocks, or unexplained TODOs.

## Rust
- Rust 2024 edition (`src/rust/Cargo.toml`) with `#![deny(unsafe_op_in_unsafe_fn)]`.
- Use RAII (`Drop`) guards for Win32/COM/Registry/GDI handles and raw resources.
- Document every `unsafe` block with concise `// SAFETY:` invariants.
- Wrap every `extern "C"` FFI entry point in `ffi_guard` (`std::panic::catch_unwind`); never unwind across the C ABI.
- Keep platform adapters strictly isolated in `jc_platform_windows` and `jc_platform_linux`.
- Format with `cargo fmt --all` and maintain zero warnings under `cargo clippy --workspace --all-targets -- -D warnings`.

## C ABI
Follow `API_CONTRACT.md`; public ABI is C-compatible and versioned.

## Python
- Type hints for public functions and service boundaries.
- Use dataclasses or typed models for structured data.
- Keep Qt widgets thin.
- Use signals/slots for worker-to-UI communication.
- No `shell=True` with user-controlled data.
- Avoid blocking I/O on GUI thread.
- Format/lint consistently with Ruff.

## Error messages
Errors must say what failed and, where possible, what the user can do. Do not leak sensitive paths or raw internal details unnecessarily.

## Dependencies
Every dependency requires purpose, license, update activity, binary size impact, and security consideration. Pin versions for reproducible builds.
