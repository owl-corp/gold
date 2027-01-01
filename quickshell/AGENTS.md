# quickshell/AGENTS.md

Stateless Quickshell layer-shell overlay (`GoldOverlay.qml`) for price checks. All state and logic live in Rust (`crates/gold/src/view.rs`); QML renders the JSON view and sends `{ type, epoch, ... }` actions back over `ui.sock`.

## QML Gotchas

- `editingFinished` also fires on focus loss — skip sending an action when the value is unchanged.
- A `TextInput` rebuilt by model updates loses edits and focus — gate model updates with `keep()` and track `root.editing` so `leaveTimer` doesn't close the panel while typing.
- `MouseArea` clicks don't move keyboard focus — call `panel.forceActiveFocus()` on button clicks so `Esc` keeps working.
- Keep `quickshell/dev/` (`Theme.qml`, `StyledText.qml`, `shell.qml`) working for standalone dev runs via `scripts/dev.sh`.
