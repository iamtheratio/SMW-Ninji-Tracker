# SMW Ninji Tracker

Count your Super Mario World Ninji runs while you play, and show them on stream.

![The overlay on a wide stream layout](docs/overlay.png)

The tracker watches your game video and reads the clock on screen. You play. It logs each attempt, death, reset and finish, then updates an overlay you can drop into OBS.

It works with a capture card or an emulator window. I built it on an FX Pak with an Elgato Game Capture 4K60 Pro.

## Get it running

You need 64-bit Windows, [FFmpeg](https://www.gyan.dev/ffmpeg/builds/) (8.1 or newer for emulators) and a capture card or emulator.

1. [Build the app](#build-it) and open `Ninji Tracker.exe`.
2. Pick `ffmpeg.exe` if the app hasn't found it. The Download FFmpeg button opens the download in your browser; unzip it first.
3. Pick your capture card or emulator under Game Video. Open the emulator first so it shows in the list.
4. Start a run. The status in the bottom left changes once the tracker finds the clock.

The list finds Mesen, Snes9x, RetroArch, bsnes, BizHawk, higan and ares. Keep the emulator window open and not minimized.

Snes9x can pause when you click another window, and the tracker waits until you click back. To keep the game running, turn off "Pause When Inactive" in its settings.

Using something else, or OBS already holds your capture card? Start the OBS virtual camera and pick that.

## Put the overlay on stream

1. Open the **Overlay** page and press **Copy**.
2. Add a Browser source in OBS and tick **Local file**.
3. Paste the location, then type in the width and height the app shows you.

The overlay starts as a Wide Strip that fits across a vertical stream. Side Panel fits a narrow column. You can change the size, font, colors and what shows, and OBS picks up your changes while it runs.

## Race a run

Open the **Compare** page and choose who you're up against:

- **Recording**: an `.mkv` or `.mp4` of any full run. Yours, or the world record.
- **Latest PB**: the run behind the Full Run PB on your overlay. If you set that PB before using the tracker, you race your recording until you beat it.
- **Another Finished Run**: any finish the tracker followed from start to goal. You can also press Compare next to it on the Attempts page.

The overlay then shows both icons on a map of the level, with your gap in seconds. Green means you're ahead.

You don't need a recording to get a map. Finish one run and the tracker draws the level from it. Moving to a new level? Press **Start New Level** under the map.

## Watch two runs side by side

Open the **Watch** page and pick a run for each side:

- **Recording**: any `.mkv` or `.mp4` of a full run.
- **Attempt**: one of your finishes. Record with OBS, Streamlabs or Meld while you play, and pick that folder under Recordings on the Settings page. The app finds the right video and jumps to the run.

Press Play. The app crops each video to the game, starts both runs together and shows the gap. You can slow down to 0.25x, speed up to 2x, or drag the bar. **Start From** lines both runs up at Section 1, Section 2, or any screen in between, so you can see who takes that part faster.

## Look back at your attempts

The **Attempts** page lists each run with its time, frames, the section and screen where it ended, and whether you played on a capture card or which emulator. Export it as text, CSV or JSON.

Resets under 2 seconds don't count. You can change that number on the Settings page.

Miscounted? Remove the attempt, or press Add Missed. Practicing? Press Pause Counting on the Live page.

## What it does with your data

- Your video stays on your PC. The tracker reads frames and throws them away.
- It opens no ports and runs no web server. The overlay is a file on your disk.
- It makes no internet connections. The download button hands a link to your browser.
- Your attempts, settings and maps sit in the `overlay` folder next to the app. Copy that folder to back them up.

## Known limits

- I've tested it on Windows 11, on Season 8 Level 1, at 60 fps. Other levels and 30 fps video are untested.
- Snes9x 1.60 is the one emulator I've played on so far. The others are untested.
- It needs the Ninji clock on screen. A webcam or alert covering the clock stops the count.
- It can't tell a death from a reset, so it counts them together.

Found a level it can't read? Open an issue with a short clip.

## Build it

Install [Rust](https://rustup.rs), then run this in PowerShell from the project folder:

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu --component llvm-tools
rustup override set stable-x86_64-pc-windows-gnu
.\build.ps1
```

You'll find `Ninji Tracker.exe` in `dist`. That one file is the whole app.

Run the tests with `.\build.ps1 -Test`.

| Folder | What's in it |
| --- | --- |
| `src` | The tracker: reads video, counts runs, builds maps. No outside packages. |
| `settings` | The app window and the attempt history. |
| `assets` | The overlay page, icons and clock digits. |
| `tests` | Tests for counting, maps and settings. |

## Credits

A fan project, not connected to Nintendo. Super Mario World and its characters belong to Nintendo.

The code is under the [MIT license](LICENSE).
