# SMW Ninji Tracker

A free Windows app that tracks your Super Mario World Ninji runs and shows them on your stream.

![The overlay on a wide stream layout](docs/overlay.png)

- **Stream overlay:** your PBs, attempts, deaths and resets, finishes and time played.
- **Live race:** you and another run on a map of the level.
- **Attempt list:** the time and screen where each attempt ended.
- **Side-by-side playback:** two runs together, so you can see where you lose time.

It works with a console and capture card, or with an emulator. You can use the app in English or German.

## Get started

### [Download Ninji Tracker](https://github.com/iamtheratio/SMW-Ninji-Tracker/releases/latest)

1. Click the `.exe` file under Assets. Put it in its own folder and open it.
2. Pick **English** or **Deutsch**, then set the season and level of the Ninji you're playing. Attempts under 2 seconds aren't counted. Change that under **Short Resets**.
3. If the app asks for FFmpeg, press **Download FFmpeg** and unzip it. Then press **Browse** and pick `ffmpeg.exe`. FFmpeg is the free program that reads your video.
4. Under **Game Video**, pick your capture card or emulator. If the game doesn't fill the picture, drag a box around it.
5. Under **Compare Against**, pick **Latest PB** or a **Recording** of a full run.
6. If you record your runs, pick your **Recordings Folder**. Press **Finish Setup** and play.

Using an emulator? Open it before step 4 so it shows in the list.

![Setup: pick your language and the season and level of the Ninji](docs/screenshots/setup-level.png)

![Setup: pick your game video and drag a box around the game](docs/screenshots/setup-video.png)

| Compare Against | Recordings Folder |
| --- | --- |
| ![Setup: Latest PB or Recording](docs/screenshots/setup-compare.png) | ![Setup: the folder your recordings save to](docs/screenshots/setup-recordings.png) |

## Live

See your run on the map and the pace chart while you play. Between runs, you see your latest attempt. Drag the chart to look around the level.

![The Live page with the map, pace chart, PBs and slow spots](docs/screenshots/live.png)

- **Pace chart:** green is ahead of the run you're racing, red is behind. The gray line is how your last 10 finishes usually go.
- **Slow Spots:** where your last 10 finishes lost the most time.
- **Finishes Over Time:** point at a dot to see that run.
- **Deaths + Resets by Screen:** where your attempts end.

The buttons at the top:

- **Pause Counting:** practice without adding attempts.
- **Last Run:** see your latest attempt on the map.
- **New Session:** set your attempt numbers back to 0. Your attempt list stays.
- **New Level:** start another Ninji.

## Levels

Each Ninji level has its own map, PBs and attempts.

1. Before you race a new Ninji, press **New Level** on the **Live** page.
2. Set the season and level, then press **Start New Level**.

To go back to an older level, pick it in the list at the top left. The whole app moves to that level, and your runs are saved there. Switch back before you race another one.

Wrong number? Press **Change Number** in **Settings**.

## Attempts

See when each attempt ended, and on which screen.

![The Attempts page with a list of attempts](docs/screenshots/attempts.png)

- **Arrows:** race against that finish.
- **Eye:** see that attempt on the map. If the eye is gray, the tracker has no path saved for it.
- **Trash can:** remove an attempt. The one at the top of the list removes every attempt your filters show. It asks first, and **Undo** works until you change levels or close the app.
- **Add Missed:** add an attempt the tracker missed.
- **Import:** add attempts from an MKV or MP4 recording. No map of the level yet? Import makes one from a finish in the recording. Attempts already in your list are not added twice, but a wrong time or a short path is corrected. Attempts you removed stay removed. Attempts from another level are left out. If the import is interrupted, pick the same recording again to continue.
- **Export:** save your list as text, CSV or JSON.

### See one attempt on the map

Press the eye next to an attempt. Your path is green, and the run you're comparing against is gray. Red marks your slowest spots. Press **Show** to jump to one. Died and kept going? A skull marks each death, and dotted lines show your retries.

![One attempt drawn on the level, with a skull for each death and its slow spot marked in red](docs/screenshots/review.png)

## Overlay

Add it to OBS:

1. On the **Overlay** page, press **Copy**.
2. In OBS, add a Browser source and tick **Local file**.
3. Paste what you copied. Then enter the width and height shown on the **Overlay** page.

![The Overlay page with a preview and what to show](docs/screenshots/overlay.png)

Pick a size. **Wide Strip** goes across your stream:

![The Overlay page with the size and level map options](docs/screenshots/overlay-options.png)

**Bottom Bar** puts every number on one line, with the map and pace chart below. It's 1920 wide, for the bottom of your game.

**Side Panel** fits a narrow space:

![The Side Panel layout with the text and color options](docs/screenshots/overlay-side.png)

### What the colors mean

- **Green line or number:** you're ahead.
- **Red line or number:** you're behind.
- **Gray line or number:** you lost time less than a screen ago. It turns red if you don't make it back.
- **Red band:** you lost time in that spot. The label says how much, and whether you stopped, turned back or went slower.
- **Gray band:** the slowest spot in your last finish.

## Compare

Pick the run you want to race against:

- **Recording:** a video of a full run, yours or someone else's.
- **Latest PB:** your best finish.
- **Another Finished Run:** a finish the tracker saved.

![The Compare page with the level map and icons](docs/screenshots/compare.png)

You can also pick an icon for each run or upload your own.

## Watch

1. Pick an attempt or a video file for each side.
2. Press **Play**.

![Two attempts side by side on the Watch page](docs/screenshots/watch.png)

- **- Frame** and **+ Frame:** move both videos one frame at a time. If one recording is missing a frame, the app skips it on both sides so the clocks match.
- **Speed:** play from 0.25x to 2x.
- **Start From:** start both runs at the same screen.

To watch your attempts, record with OBS, Streamlabs or Meld while the tracker is open. The app finds each attempt in your recordings.

Recording in standard MP4? Stop recording before you open **Watch**. MKV works while you record.

## Settings

Change your language, FFmpeg, game video or recordings folder. You can also choose which short resets to ignore.

Under **Personal Bests**, pick where your PBs come from:

- **Fastest of Both:** the faster of the two below.
- **Game Screen:** the times in the top left of your game.
- **Saved Attempts:** the fastest times in your attempt list.
- **Your Own Time:** type a time to use it instead, until you beat it.

![The Settings page](docs/screenshots/preferences.png)

## Common questions

**Windows says it protected my PC. What do I do?**
Click **More info**, then **Run anyway**. Windows warns you because the app isn't signed. Do this only if you downloaded it from this page. You can also [build it yourself](docs/building.md).

**Can I use the app in German?**
Yes. Pick **Deutsch** in **Settings**. The overlay on your stream changes too. Exported files stay in English.

![The Attempts page in German](docs/screenshots/german.png)

See a German word that's wrong? [Open an issue](https://github.com/iamtheratio/SMW-Ninji-Tracker/issues), or fix it in [german.txt](assets/languages/german.txt).

**Do my quick resets count?**
Not if they're under 2 seconds. You can change that in **Settings**.

**It counted something wrong. Can I fix it?**
Yes. On the **Attempts** page, press the trash can to remove an attempt, or **Add Missed** to add one.

**My PB is wrong. Can I fix it?**
Yes. In **Settings**, pick another choice under **Personal Bests** or type your own time.

**The map looks wrong. Can I fix it?**
Yes. On the **Compare** page, press **Regenerate Map**, then finish a run. You keep your attempts and the run you're racing.

**It stopped counting. Why?**
Check that your webcam or an alert isn't covering the Ninji clock. The tracker reads that clock. The whole game must be in the picture: if the right edge cuts off most of the last digit, the tracker refuses the recording, because its times could be wrong.

Using an emulator? Don't minimize it. In Snes9x, turn off "Pause When Inactive" so it keeps running when you click another window.

**My capture card or emulator isn't in the list. What do I do?**
Start the virtual camera in OBS and pick that.

**Does my video or data go anywhere?**
No. It stays on your PC. To back it up, copy the `data` folder next to the app.

**How do I update without losing my attempts?**
Close the app, then replace the old `.exe` with the new one in the same folder. Your attempts are in the `data` folder next to it, so an `.exe` in a new folder starts empty.

## Known limits

- I've tested it on Season 8 Level 1 with a capture card and Snes9x. Another runner has used it with RetroArch. Other levels and emulators may have problems.
- It can't tell a death from a reset, so it counts them together.

Something not working? [Open an issue](https://github.com/iamtheratio/SMW-Ninji-Tracker/issues) and add a short clip if you can. Attach the log too: press **Open Log** at the bottom of **Settings**, then save a copy from Notepad. Your Windows user name is taken out of the folder paths, but the names of your recordings and the folder they are in stay in.

---

This is a fan project, not connected to Nintendo. Super Mario World and its characters belong to Nintendo. The code is free to use under the [MIT license](LICENSE).
