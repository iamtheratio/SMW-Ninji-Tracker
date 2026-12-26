# Build the app

You need 64-bit Windows and [Rust](https://rustup.rs). Run this in PowerShell from the project folder:

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu --component llvm-tools
rustup override set stable-x86_64-pc-windows-gnu
.\build.ps1
```

You'll find `Ninji Tracker.exe` in `dist`. That one file is the whole app.

Reading an emulator window needs FFmpeg 8.1 or newer.

Run the tests with `.\build.ps1 -Test`.

| Folder | What's in it |
| --- | --- |
| `src` | The tracker: reads video, counts runs, builds maps. No outside packages. |
| `settings` | The app window and the attempt history. |
| `assets` | The overlay page, icons and clock digits. |
| `tests` | Tests for counting, maps and settings. |
