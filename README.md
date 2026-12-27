# SMW Ninji Tracker

Play your Super Mario World Ninji runs. The tracker counts them for you.

![The overlay on a wide stream layout](docs/overlay.png)

You get:

- **A stream overlay** with your attempts, deaths and resets, finishes, time played and PBs.
- **A live race** against your PB or anyone else's run, with both of you on a map of the level.
- **A list of your attempts**, with the time and the screen where each one ended.
- **Side-by-side playback** of any two runs, so you can see where you lose time.

It works on Windows with a console and capture card, or with an emulator.

## Get started

### [Download Ninji Tracker](https://github.com/iamtheratio/SMW-Ninji-Tracker/releases/latest)

1. On the download page, click the `.exe` file under Assets. Put it in its own folder and open it.
2. The app needs FFmpeg, a free video program. If you don't have it, press **Download FFmpeg**, unzip it, then pick `ffmpeg.exe`.
3. Under **Game Video**, pick your capture card or emulator. Open your emulator first so it shows up.
4. Start a run. Your first attempt shows on the **Live** page when it ends.

## Add the overlay to your stream

1. Open the **Overlay** page and press **Copy**.
2. In OBS, add a Browser source and tick **Local file**.
3. Paste what you copied, then type in the width and height the app shows you.

**Wide Strip** goes across your stream. **Side Panel** fits a narrow space. You can change the colors, font, size and icons, and pick what shows.

## Race a run

On the **Compare** page, pick who you're racing:

- **Recording**: a video of any full run, yours or someone else's.
- **Latest PB**: your best run.
- **Another Finished Run**: any finish the tracker saved.

Your overlay shows both icons on the level and how far ahead or behind you are. Green means you're ahead.

Red bands mark where this run is losing time, how much, and why: Stopped, Turned Back or Slower. New lost time is gray for one screen first, so a slow setup that pays off is not marked red. The bands clear when you reset. The gray band marks the worst spot of your last finish.

## Look back at an attempt

Press the eye icon next to any attempt on the **Attempts** page, or **Last Run** on the **Live** page. You see the whole level with your path, the pace chart and your slowest spots, and you can scroll through it while you keep playing.

Playing a new level? Press **Start New Level** on the same page. The tracker draws the new map from your next finish.

## Watch two runs side by side

1. Open the **Watch** page.
2. Pick a video file or one of your attempts for each side.
3. Press **Play**.

Both runs start together. Slow them down, speed them up, or use **Start From** to line them up at a section or screen.

To watch your own attempts, record with OBS, Streamlabs or Meld while you play. Then go to **Settings** and pick your recordings folder once. The app finds the right video for each attempt.

## Common questions

**Windows says it protected my PC. What do I do?**
Windows shows this for apps it doesn't recognize, and this one isn't signed. If you downloaded it from this page, click **More info**, then **Run anyway**. You can also [build it yourself](docs/building.md).

**Do my quick resets count?**
Resets under 2 seconds don't count. You can change that in Settings.

**It counted something wrong. Can I fix it?**
Yes. On the **Attempts** page, press the trash can to remove an attempt, or **Add Missed** to add one.

**Can I practice without it counting?**
Press **Pause Counting** on the Live page.

**It stopped counting. Why?**
The tracker reads the Ninji clock on your screen, so check that your webcam or an alert isn't covering it. If you use an emulator, don't minimize it. Snes9x can also pause when you click another window. Turn off "Pause When Inactive" in its settings.

**My capture card or emulator isn't in the list.**
Start the virtual camera in OBS and pick that.

**Does my video or data go anywhere?**
No. Everything stays on your PC. To back it up, copy the `overlay` folder next to the app.

## Good to know

- I've tested it on Season 8 Level 1 with a capture card and Snes9x, and another runner has used it with RetroArch. Other levels and emulators may have problems.
- It can't tell a death from a reset, so it counts them together.

Something not working? [Open an issue](https://github.com/iamtheratio/SMW-Ninji-Tracker/issues) and add a short clip if you can.

---

This is a fan project, not connected to Nintendo. Super Mario World and its characters belong to Nintendo. The code is free to use under the [MIT license](LICENSE).
