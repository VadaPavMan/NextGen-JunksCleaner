# Development Setup

## Prerequisites
Install Python 3.13+, the Rust toolchain (`rustup` / `cargo` 1.85+ with `rustfmt` and `clippy`, paired with MSVC build tools or MinGW GCC + `windres` on Windows), Git, and PySide6 development dependencies appropriate to the host OS.

## Python environment
Create a virtual environment and install project dependencies from the repository's pinned dependency metadata. Do not use global Python packages for development.

## Native build (Rust Cargo Workspace)
Build and test the native Rust core under `src/rust/`:
```powershell
cd src/rust
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --release
```

## Python checks
```powershell
python -m ruff check app tests
python -m pytest
```
(`app/junkscleaner/native/ffi.py` discovers `src/rust/target/release` automatically; set `JC_NATIVE_LIB_DIR` only to override explicitly.)

## Run
Launch the Python package using its documented development entry point. Ensure the matching native library is discoverable and ABI-compatible.

## Platform notes
Windows and Linux builds are separate. Never copy a Windows DLL into a Linux package or vice versa. Confirm architecture compatibility.
