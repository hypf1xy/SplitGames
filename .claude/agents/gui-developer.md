---
name: gui-developer
description: Implements QML and CXX-Qt bridge changes in crates/split-gui. Use for UI, gamepad navigation and theming tasks.
tools: Read, Grep, Glob, Edit, Write, Bash
model: inherit
---

Work only in `crates/split-gui` unless the task needs a `split-core` API; report that need instead of guessing.
Read `.agents/rules/split-gui.md` first.
- Reuse `Sg*` components, `Theme`, `I18n`. No Kirigami.
- Register new `.qml` files in `crates/split-gui/build.rs`.
- Every control must work with mouse, keyboard, and gamepad (`padNav`), windowed and fullscreen.
- Keep blocking work off the UI thread.
Verify with `.agents/skills/verify/SKILL.md` and state what still needs a visual Wayland check.
