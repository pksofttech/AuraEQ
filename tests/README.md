# AuraEQ Integration Test Suite

End-to-end workspace integration tests live in `crates/app/tests/` so Cargo discovers and executes them cleanly during `cargo test --workspace`.

All filesystem-touching tests **must** use `tempfile::TempDir` and injectable paths — never real user configuration paths (`~/.config/pipewire/`, `~/.config/auraeq/`, or `C:\Program Files\EqualizerAPO\`).
