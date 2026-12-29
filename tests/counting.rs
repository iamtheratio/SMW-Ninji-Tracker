use ninji_tracker::attempts::{Ending, Outcome, Watcher};
use ninji_tracker::bests::Reader;
use ninji_tracker::overlay::script;
use ninji_tracker::tally::Tally;
use ninji_tracker::timer::{FRAME_BYTES, HEIGHT, Place, Row, WIDTH, digit_level, find, read};

const PLACE: Place = Place { left: 281.0, top: 3.0, wide: 2.6, tall: 2.3 };

fn picture(rows: &[(usize, u32)], place: Place) -> Vec<u8> {
    let mut frame = vec![60; FRAME_BYTES];
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let across = (x as f32 + 0.5 - place.left) / place.wide - 192.0;
            let down = (y as f32 + 0.5 - place.top) / place.tall;
            for &(row, time) in rows {
                let digits =
                    [time / 60000, time / 6000 % 10, 99, time / 1000 % 6, time / 100 % 10, 99, time / 10 % 10, time % 10];
                let inside = (0.0..64.0).contains(&across) && (0.0..8.0).contains(&(down - row as f32));
                if inside && digits[across as usize / 8] < 10 {
                    let digit = digits[across as usize / 8] as usize;
                    let level = digit_level(digit, down as usize - row, across as usize % 8);
                    frame[y * WIDTH + x] = (60.0 + 195.0 * level) as u8;
                }
            }
        }
    }
    frame
}

fn dark(frames: usize) -> Vec<Vec<u8>> {
    vec![vec![0; FRAME_BYTES]; frames]
}

fn run(end: u32) -> Vec<Vec<u8>> {
    play(0, end)
}

fn play(start: u32, end: u32) -> Vec<Vec<u8>> {
    (start..end).step_by(2).map(|time| picture(&[(8, time)], PLACE)).collect()
}

fn endings(frames: &[Vec<u8>]) -> Vec<(Outcome, u32)> {
    let mut watcher = Watcher::default();
    frames.iter().filter_map(|frame| watcher.feed(frame)).map(|ending| (ending.outcome, ending.time)).collect()
}

fn failed_at(frame: u64) -> Option<Ending> {
    Some(Ending { outcome: Outcome::Failed, frame, time: 90, part_one: None })
}

#[test]
fn finds_the_timer_wherever_the_game_sits() {
    let places = [(276.0, 2.0, 2.66, 2.32), (297.0, 2.0, 2.49, 2.32), (100.0, 40.0, 1.75, 1.75)];
    for (left, top, wide, tall) in places {
        let place = Place { left, top, wide, tall };
        let found = find(&picture(&[(8, 1234)], place)).expect("timer not found");
        assert_eq!(read(&picture(&[(8, 2972)], place), found, Row::Total), Some(2972));
    }
}

#[test]
fn remembers_the_timer_when_the_clock_is_past_a_minute() {
    let long = picture(&[(8, 87_886)], PLACE);
    let mut lost = Watcher::default();
    lost.feed(&long);
    assert!(lost.timer_lost());
    let remembered = Place::parse(&PLACE.write());
    assert_eq!(remembered, Some(PLACE));
    let mut watcher = Watcher::knowing(remembered);
    watcher.feed(&long);
    assert!(!watcher.timer_lost());
    assert_eq!(read(&long, PLACE, Row::Total), Some(87_886));
    for nonsense in ["", "1,2,3", "NaN,0,2,2", "0,0,900,2", "a,b,c,d"] {
        assert_eq!(Place::parse(nonsense), None);
    }
}

#[test]
fn finds_the_game_again_after_it_moves() {
    let moved = Place { left: 100.0, top: 40.0, wide: 1.75, tall: 1.75 };
    let mut frames = run(90);
    frames.extend(dark(190));
    frames.extend(vec![picture(&[(8, 40)], moved); 320]);
    let mut watcher = Watcher::default();
    for frame in &frames {
        watcher.feed(frame);
    }
    assert!(!watcher.timer_lost());
    assert!(watcher.place().is_some_and(|place| (place.left - moved.left).abs() < 3.0));
}

#[test]
fn only_a_chosen_recording_may_start_late() {
    let late = play(140, 200);
    let mut live = Watcher::default();
    let mut chosen = Watcher::allowing_late_starts(None);
    for frame in &late {
        live.feed(frame);
        chosen.feed(frame);
    }
    assert_eq!((live.running(), chosen.running()), (None, Some(198)));
}

#[test]
fn does_not_invent_a_timer() {
    let mut seed = 1_u32;
    let noise: Vec<u8> = (0..FRAME_BYTES)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 24) as u8
        })
        .collect();
    assert!(find(&noise).is_none());
    assert!(find(&vec![0; FRAME_BYTES]).is_none());
    assert!(find(&vec![255; FRAME_BYTES]).is_none());
}

#[test]
fn counts_failed_and_finished_attempts() {
    let finish = picture(&[(8, 300), (16, 140), (24, 160)], PLACE);
    let frames = [run(130), dark(60), run(300), vec![finish; 20], dark(60), run(40)].concat();
    assert_eq!(endings(&frames), [(Outcome::Failed, 128), (Outcome::Finished, 300)]);
}

#[test]
fn keeps_the_part_one_time_even_when_part_two_fails() {
    let second = |end: u32| (140..end).step_by(2).map(|time| picture(&[(8, time), (16, 140)], PLACE)).collect::<Vec<_>>();
    let finish = picture(&[(8, 300), (16, 140), (24, 160)], PLACE);
    let died_early = picture(&[(8, 4), (16, 140)], PLACE);
    let frames =
        [run(140), second(260), vec![died_early; 5], run(140), second(302), vec![finish; 20], run(130), dark(30), run(40)];
    let mut watcher = Watcher::default();
    let parts: Vec<_> = frames
        .concat()
        .iter()
        .filter_map(|frame| watcher.feed(frame))
        .map(|ending| (ending.outcome, ending.time, ending.part_one))
        .collect();
    let expected = [(Outcome::Failed, 258, Some(140)), (Outcome::Finished, 300, Some(140)), (Outcome::Failed, 128, None)];
    assert_eq!(parts, expected);
}

fn second_part(end: u32) -> Vec<Vec<u8>> {
    (140..end).step_by(2).map(|time| picture(&[(8, time), (16, 140)], PLACE)).collect()
}

fn covered(mut frame: Vec<u8>, cells: std::ops::Range<usize>) -> Vec<u8> {
    let side = |cell: usize| (PLACE.left + (192 + cell * 8) as f32 * PLACE.wide) as usize;
    let line = |row: f32| (PLACE.top + row * PLACE.tall) as usize;
    for y in line(24.0)..line(33.0) {
        frame[y * WIDTH + side(cells.start)..y * WIDTH + side(cells.end).min(WIDTH)].fill(200);
    }
    frame
}

#[test]
fn a_partly_covered_part_two_is_still_a_finish() {
    let finish = picture(&[(8, 1300), (16, 140), (24, 1160)], PLACE);
    let ends_with = |last: Vec<u8>| endings(&[run(140), second_part(1302), vec![last; 20], dark(60), run(40)].concat());
    assert_eq!(ends_with(covered(finish.clone(), 6..8)), [(Outcome::Finished, 1300)]);
    assert_eq!(ends_with(covered(finish, 0..8)), [(Outcome::Failed, 1300)]);
    let other = picture(&[(8, 1300), (16, 140), (24, 1290)], PLACE);
    assert_eq!(ends_with(covered(other, 6..8)), [(Outcome::Failed, 1300)]);
}

#[test]
fn a_flickering_part_two_is_still_a_finish() {
    let finish = picture(&[(8, 300), (16, 140), (24, 160)], PLACE);
    let flicker = [finish.clone(), covered(finish, 0..8)].concat();
    let blinking: Vec<_> = (0..10).flat_map(|_| flicker.chunks(FRAME_BYTES).map(<[u8]>::to_vec).collect::<Vec<_>>()).collect();
    assert_eq!(endings(&[run(140), second_part(302), blinking, dark(60), run(40)].concat()), [(Outcome::Finished, 300)]);
}

#[test]
fn a_paused_second_part_is_not_a_finish() {
    let paused = vec![picture(&[(8, 258), (16, 140)], PLACE); 200];
    assert_eq!(endings(&[run(140), second_part(260), paused].concat()), []);
}

#[test]
fn the_part_one_line_is_not_taken_for_the_clock() {
    for rows in [vec![(8, 2782), (16, 1368)], vec![(8, 2960), (16, 1362), (24, 1598)]] {
        let found = find(&picture(&rows, PLACE)).expect("timer not found");
        assert_eq!(read(&picture(&rows, PLACE), found, Row::Total), Some(rows[0].1));
    }
    let low = Place { top: PLACE.top + 8.0 * PLACE.tall, ..PLACE };
    let mut watcher = Watcher::knowing(Some(low));
    watcher.feed(&picture(&[(8, 2782), (16, 1368)], PLACE));
    assert!(watcher.place().is_some_and(|place| (place.top - PLACE.top).abs() < 2.0));
}

#[test]
fn a_frozen_timer_is_not_a_finish() {
    let frames = [run(200), vec![picture(&[(8, 198)], PLACE); 200]].concat();
    assert_eq!(endings(&frames), []);
}

#[test]
fn pausing_keeps_the_attempt_that_just_ended() {
    let mut tally = Tally::default();
    tally.advance(10, failed_at(10), None);
    tally.set_paused(true);
    tally.advance(20, failed_at(20), None);
    assert_eq!(tally.counts().attempts, 1);
    tally.set_paused(false);
    tally.advance(30, failed_at(30), None);
    assert_eq!(tally.counts().attempts, 2);
}

#[test]
fn starting_over_ignores_what_came_before() {
    let mut tally = Tally::default();
    tally.advance(10, failed_at(10), None);
    tally.start_over();
    assert_eq!(tally.counts().attempts, 0);
    tally.advance(50, failed_at(50), None);
    assert_eq!(tally.counts().attempts, 1);
}

#[test]
fn corrections_survive_a_restart() {
    let file = std::env::temp_dir().join(format!("ninji-tracker-test-{}.txt", std::process::id()));
    let mut tally = Tally::default();
    tally.remove(Outcome::Failed, None);
    assert_eq!(tally.counts().failed, 0);
    tally.add(Outcome::Failed, None);
    tally.add(Outcome::Failed, None);
    tally.save(&file).unwrap();
    assert_eq!(Tally::load(&file).unwrap().counts().failed, 2);
    std::fs::write(&file, "recording=live\nfrom=0\nfailed=3\nfinished=1\n").unwrap();
    assert_eq!(Tally::load(&file).unwrap().counts().attempts, 4);
    std::fs::write(&file, "from=hello\n<script>").unwrap();
    assert_eq!(Tally::load(&file).unwrap().counts().attempts, 0);
    assert_eq!(std::fs::read_to_string(file.with_extension("old")).unwrap(), "from=hello\n<script>");
    std::fs::remove_file(file.with_extension("old")).unwrap();
}

#[test]
fn a_removed_attempt_takes_its_time_with_it() {
    let mut tally = Tally::default();
    for (frame, time) in [(10, 1200), (20, 3000)] {
        tally.advance(frame, Some(Ending { outcome: Outcome::Finished, frame, time, part_one: None }), None);
    }
    let before = tally.counts();
    tally.remove(Outcome::Finished, Some(1200));
    let counts = tally.counts();
    assert_eq!((counts.finished, counts.best, counts.played_seconds), (1, Some(3000), 25));
    tally.add(Outcome::Finished, Some(1200));
    assert_eq!(tally.counts(), before);
}

#[test]
fn the_overlay_gets_plain_numbers() {
    let mut tally = Tally::default();
    tally.advance(5, failed_at(5), None);
    assert_eq!(script(&tally.counts()), "show({\"attempts\":1,\"failed\":1,\"finished\":0,\"played\":0});\n");
}

#[test]
fn playing_time_ignores_paused_play() {
    let mut tally = Tally::default();
    let ending = Some(Ending { outcome: Outcome::Failed, frame: 10, time: 1200, part_one: None });
    tally.advance(10, ending, None);
    tally.advance(20, None, Some(600));
    assert_eq!(tally.counts().played_seconds, 15);
    tally.set_paused(true);
    assert_eq!(tally.counts().played_seconds, 10);
}

#[test]
fn reads_the_timer_over_white_scenery() {
    let mut frame = picture(&[(8, 730)], PLACE);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let across = (x as f32 + 0.5 - PLACE.left) / PLACE.wide - 192.0;
            let down = (y as f32 + 0.5 - PLACE.top) / PLACE.tall - 8.0;
            let near_digit = (-1..=1).any(|dy| {
                (-1..=1).any(|dx| {
                    let (column, row) = (across.floor() as i32 + dx, down.floor() as i32 + dy);
                    let cells = [0, 0, 99, 0, 7, 99, 3, 0];
                    (0..64).contains(&column) && (0..8).contains(&row) && {
                        let digit = cells[column as usize / 8];
                        digit < 10 && digit_level(digit, row as usize, column as usize % 8) > 0.5
                    }
                })
            });
            if !near_digit {
                frame[y * WIDTH + x] = 245;
            }
        }
    }
    assert_eq!(read(&frame, PLACE, Row::Total), Some(730));
}

#[test]
fn a_live_session_survives_a_restart() {
    let file = std::env::temp_dir().join(format!("ninji-tracker-live-{}.txt", std::process::id()));
    let mut tally = Tally::default();
    tally.resume();
    tally.advance(500, failed_at(500), None);
    tally.save(&file).unwrap();
    let mut again = Tally::load(&file).unwrap();
    again.resume();
    again.advance(5, failed_at(5), None);
    assert_eq!(again.counts().attempts, 2);
    again.set_paused(true);
    again.advance(9, failed_at(9), None);
    assert_eq!(again.counts().attempts, 2);
    std::fs::remove_file(&file).unwrap();
}

#[test]
fn save_state_practice_is_not_counted() {
    let finish = picture(&[(8, 700), (16, 300), (24, 400)], PLACE);
    let practice = [play(400, 600), dark(30), play(400, 700), vec![finish; 20], play(400, 560)].concat();
    let frames = [run(600), dark(30), practice, dark(60), run(200), dark(60), run(40)].concat();
    assert_eq!(endings(&frames), [(Outcome::Failed, 598), (Outcome::Failed, 198)]);
}

#[test]
fn a_save_state_further_ahead_is_practice() {
    let frames = [run(200), play(1427, 1600), dark(60), run(40)].concat();
    assert_eq!(endings(&frames), [(Outcome::Failed, 198)]);
}

#[test]
fn a_hidden_timer_does_not_end_the_run() {
    let frames = [run(300), dark(150), play(600, 800), dark(60), run(40)].concat();
    assert_eq!(endings(&frames), [(Outcome::Failed, 798)]);
}

#[test]
fn practicing_ends_when_a_run_starts_from_zero() {
    let mut watcher = Watcher::default();
    let mut feed = |frames: Vec<Vec<u8>>| {
        for frame in &frames {
            watcher.feed(frame);
        }
        watcher.running().is_some()
    };
    assert!(feed(run(300)));
    assert!(!feed(play(150, 280)));
    assert!(feed(run(40)));
}

#[test]
fn reads_the_bests_from_the_top_left_corner() {
    let corner = Place { left: PLACE.left - 192.0 * PLACE.wide, ..PLACE };
    let right = Place { left: 0.0, ..PLACE };
    let shown =
        |sum: u32| picture(&[(0, 2972), (8, sum), (16, 1352), (24, 1590)], Place { left: right.left - 192.0 * 2.6, ..corner });
    let feed = |frame: &[u8], checks: u32| {
        let mut reader = Reader::default();
        (0..checks * 30).filter_map(|_| reader.feed(frame, right)).collect::<Vec<_>>()
    };
    assert_eq!(feed(&shown(2942), 2), Vec::<[u32; 4]>::new());
    assert_eq!(feed(&shown(2942), 9), [[1352, 1590, 2942, 2972]]);
    assert_eq!(feed(&shown(2943), 9), Vec::<[u32; 4]>::new());
}

fn cut_run(columns: f32, read_as: impl Fn(u32) -> u32) -> (Vec<(Outcome, u32)>, Watcher) {
    let place = Place { left: WIDTH as f32 - (248.0 + columns) * PLACE.wide, ..PLACE };
    let mut frames: Vec<_> = (0..700).step_by(2).map(|time| picture(&[(8, read_as(time))], place)).collect();
    frames.extend(vec![picture(&[(8, read_as(698)), (16, 300), (24, 398)], place); 20]);
    let mut watcher = Watcher::default();
    let endings = frames.iter().filter_map(|frame| watcher.feed(frame)).map(|ending| (ending.outcome, ending.time)).collect();
    (endings, watcher)
}

#[test]
fn a_cut_clock_is_right_or_refused() {
    for columns in [8.0, 6.0, 5.4] {
        assert_eq!(cut_run(columns, |time| time).0, [(Outcome::Finished, 698)], "{columns} columns");
    }
    for columns in [2.5, 1.5] {
        let (endings, watcher) = cut_run(columns, |time| time);
        assert_eq!(endings, [], "{columns} columns");
        assert!(watcher.is_cut_off() && watcher.is_unproven());
    }
}

#[test]
fn a_clock_that_never_shows_an_eight_is_refused() {
    let covered = |time: u32| if time % 10 == 8 { time - 2 } else { time };
    let (endings, watcher) = cut_run(12.0, covered);
    assert_eq!(endings, []);
    assert!(watcher.is_cut_off());
}

#[test]
fn a_clock_that_was_covered_counts_again_once_it_is_right() {
    let covered = |time: u32| if time % 10 == 8 { time - 2 } else { time };
    for remembered in [None, Some(PLACE)] {
        let mut watcher = Watcher::knowing(remembered);
        let mistaken = (0..3000).step_by(2).filter_map(|time| watcher.feed(&picture(&[(8, covered(time))], PLACE))).count();
        assert_eq!(mistaken, 0);
        for time in (0..2000).step_by(2) {
            watcher.feed(&picture(&[(8, time)], PLACE));
        }
        let restart = (0..100).step_by(2).filter_map(|time| watcher.feed(&picture(&[(8, time)], PLACE)));
        assert_eq!(restart.map(|ending| ending.time).collect::<Vec<_>>(), [1998]);
        assert!(!watcher.is_cut_off() && !watcher.is_unproven());
    }
}

#[test]
fn a_wrong_saved_place_is_dropped_and_found_again() {
    let place = Place { left: 100.0, top: 40.0, wide: 1.75, tall: 1.75 };
    let mistaken = |time: u32| picture(&[(8, time / 10 * 10 + 6)], PLACE);
    let mut watcher = Watcher::knowing(Some(PLACE));
    for time in (0..3000).step_by(2) {
        watcher.feed(&mistaken(time));
    }
    assert!((0..700).step_by(2).filter_map(|time| watcher.feed(&picture(&[(8, time)], place))).count() <= 1);
    assert!(watcher.place().is_some_and(|found| (found.left - place.left).abs() < 3.0));
    assert!(!watcher.is_unproven());
}
