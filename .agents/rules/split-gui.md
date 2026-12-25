---
trigger: glob
globs: "**/crates/split-gui/**"
description: "CXX-Qt 0.10, QtQuick.Controls.Basic QML, build.rs registration, Theme/I18n, and gamepad UI rules."
---

# split-gui Rules

- Built as `target/release/split-gui`, installed as `~/.local/bin/split-gui-rs` (`desktopFileName = "split-gui"`, `Icon=splitgames`).
- Stack: CXX-Qt 0.10 + `QtQuick.Controls.Basic`/`Templates` + custom `Theme`, `I18n`, `Sg*`. **No Kirigami.**
- Register every new `.qml` file in `crates/split-gui/build.rs` (`SINGLETON_QML` or `COMPONENT_QML`).
- Prefer typed `QAbstractListModel` (`src/models.rs`) over new JSON string properties.
- Every control must work with mouse, keyboard, and gamepad (`padNav`), windowed and fullscreen. Keep blocking work off the UI thread.
- Use `Theme.*` tokens and `I18n.tr(en, tr)` / `I18n.t(...)` for all user-facing strings (instant EN/TR switch).
- Keep default window mode **normal** (`--gamepad`/`--fullscreen` enables fullscreen; `--windowed` forces normal; `F11` toggles). Keep `Shortcut` items inside `appFocusScope` with `Qt.ApplicationShortcut`.
- Keep `ALLOWED_SETTINGS`, `BLOCKED_PREFIXES`, and `BLOCKED_KEYS` strict in `bridge.rs::apply_fix_json` — never let recipes inject `LD_*`, `PROTON*`, `WINE*`, `SPLIT_*`, `PATH`, etc.
- Work only in `crates/split-gui` unless the task needs a `split-core` API; report that need instead of guessing. Do not add Qt deps to `split-core`.
