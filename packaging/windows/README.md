# Windows Packaging Notes

## Building the Release Binary

```powershell
cargo build --release -p aura-app --bin auraeq
```

The standalone executable will be emitted to:

```text
target\release\auraeq.exe
```

## Planned Installer Packaging (v0.4)
- WiX Toolset (`.msi`) or NSIS installer bundling `auraeq.exe`, `assets/auraeq.svg` converted to `.ico`, and Start Menu shortcut.
- Optional check prompting the user if Equalizer APO is not yet installed.
