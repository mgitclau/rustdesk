# AfterSaleRD (modified RustDesk 1.5.3)

This branch is a modified version of RustDesk 1.5.3 (upstream tag `1.5.3`,
commit `95cca3f661f635b3cc85c04935fe8d96d8f432ef`), modified by the AfterSale
project (2026-12). It is built only for Windows (x64, ARM64) and runs as a
portable app next to any stock RustDesk on the same machine.

Changes (all marked with `AfterSale fork` comments):

| Where | Change | Why |
|---|---|---|
| `libs/hbb_common` -> `mgitclau/hbb_common` branch `aftersale-1.5.3`, `src/config.rs` | `APP_NAME` default `RustDesk` -> `AfterSaleRD` | own config/log dir (`%APPDATA%\AfterSaleRD`), IPC pipes (`\\.\pipe\AfterSaleRD\...`), window title, process names |
| same file, `Config::get_auto_id()` | XOR the MAC-derived id with `0x15F3A7C9` before the 29-bit mask; force 9 digits | deterministic per machine but never equal to the stock RustDesk id on that machine |
| `src/privacy_mode/win_topmost_window.rs`, `libs/portable/src/main.rs` | privacy-mode broker `RuntimeBroker_rustdesk.exe` -> `RuntimeBroker_aftersalerd.exe` | stock RustDesk `taskkill`s that image name on every start |
| `.gitmodules` | hbb_common URL -> `https://github.com/mgitclau/hbb_common` | the patched submodule |
| `.github/workflows/aftersale-windows.yml` | Windows-only build; inner exe renamed to `AfterSaleRD.exe` before packing | portable shell unpacks to `%LOCALAPPDATA%\aftersalerd\` |
| `.github/workflows/*` | upstream workflows with their own triggers removed | keep the fork's Actions quiet |

License: AGPL-3.0, see `LICENCE`. Binaries are published as releases of
this repository; each release tag is the exact source it was built from.
