# AfterSaleRD (modified RustDesk 1.5.3)

This branch is a modified version of RustDesk 1.5.3 (upstream tag `1.5.3`,
commit `95cca3f661f635b3cc85c04935fe8d96d8f432ef`), modified by the AfterSale
project (2026-12). It is built only for Windows (x64, ARM64) and runs as a
portable app next to any stock RustDesk on the same machine.

Since `1.5.3-as2` the release is a **headless engine** (cargo feature
`aftersale-headless`, no Flutter, no UI): the AfterSale controlled program runs
`AfterSaleRD.exe --server`, is the only window the customer sees, and talks to
the engine through a control pipe (`src/aftersale.rs` documents the protocol).
`1.5.3-as1` was the Flutter build in the portable shell.

Changes (all marked with `AfterSale fork` comments):

| Where | Change | Why |
|---|---|---|
| `libs/hbb_common` -> `mgitclau/hbb_common` branch `aftersale-1.5.3`, `src/config.rs` | `APP_NAME` default `RustDesk` -> `AfterSaleRD` | own config/log dir (`%APPDATA%\AfterSaleRD`), IPC pipes (`\\.\pipe\AfterSaleRD\...`), window title, process names |
| same file, `Config::get_auto_id()` | XOR the MAC-derived id with `0x15F3A7C9` before the 29-bit mask; force 9 digits | deterministic per machine but never equal to the stock RustDesk id on that machine |
| `src/privacy_mode/win_topmost_window.rs`, `libs/portable/src/main.rs` | privacy-mode broker `RuntimeBroker_rustdesk.exe` -> `RuntimeBroker_aftersalerd.exe` | stock RustDesk `taskkill`s that image name on every start |
| `.gitmodules` | hbb_common URL -> `https://github.com/mgitclau/hbb_common` | the patched submodule |
| `Cargo.toml`, `build.rs` | feature `aftersale-headless`; it embeds `res/manifest.xml` + icon like the sciter build | Windows 10 compatibility and per-monitor DPI awareness without the Flutter runner |
| `src/aftersale.rs` (new), `src/lib.rs`, `src/core_main.rs` | `--server` also serves the connection-manager pipe `_cm` with a headless `InvokeUiCM` and, when `AFTERSALE_API_TOKEN` is set, the control pipe `_aftersale` (status / set_password / disconnect_all) | no `--cm` window; file transfer etc. keep working; the AfterSale program sees connections and can disconnect them |
| `src/main.rs` | UI entry of the non-Flutter build: `--cm` runs the headless CM, everything else exits | no sciter UI (`sciter.dll` is not shipped) |
| `src/ipc.rs` | `_aftersale` gets the current-user + SYSTEM ACL of the portable-service pipe | only the same Windows user can reach the control pipe (plus the token) |
| `.github/workflows/aftersale-windows.yml` | Windows-only headless build (`cargo build --features aftersale-headless,hwcodec[,vram] --bin rustdesk`), renamed to `AfterSaleRD.exe`, smoke test of the control pipe | — |
| `.github/workflows/*` | upstream workflows with their own triggers removed | keep the fork's Actions quiet |

License: AGPL-3.0, see `LICENCE`. Binaries are published as releases of
this repository; each release tag is the exact source it was built from.
