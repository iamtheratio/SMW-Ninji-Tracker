use ninji_tracker::area::Area;
use ninji_tracker::attempts::{Ending, Outcome};
use ninji_tracker::bests::Origin;
use ninji_tracker::config::{Against, Config, Watched, read_time};
use ninji_tracker::control::{Command, Ended, Found, Message, Reached, Report, Scanned, Status};
use ninji_tracker::language::Language;
use ninji_tracker::look::{Case, Look};
use ninji_tracker::progress::Spot;
use ninji_tracker::tally::{Counts, Tally};

#[test]
fn each_ending_reaches_the_window() {
    let ending = Ending { outcome: Outcome::Finished, frame: 90, time: 2986, part_one: Some(1320) };
    let ended = Ended { outcome: Outcome::Finished, time: Some(2986), part_one: Some(1320), reached: None };
    assert_eq!(Message::read(&Message::ended(ending, None)), Some(Message::Ended(ended)));
    let spot = Spot { section: 0, x: 1300, y: 40, time: 990, gap: Some(-12) };
    let ending = Ending { part_one: None, ..ending };
    let ended = Ended { part_one: None, reached: Some(Reached { section: 1, screen: 6 }), ..ended };
    assert_eq!(Message::read(&Message::ended(ending, Some(spot))), Some(Message::Ended(ended)));
    for spot in [spot, Spot { gap: None, ..spot }] {
        assert_eq!(Message::read(&spot.line()), Some(Message::Spot(spot)));
    }
    assert_eq!(Message::read(&Message::split(1352)), Some(Message::Split(1352)));
    let bests = [1352, 1590, 2942, 2972];
    assert_eq!(Message::read(&Message::bests(bests)), Some(Message::Bests(bests)));
    for wrong in ["bests,1352,1590,2943,2972", "bests,1352,1590,2942,2900", "bests,0,0,0,0", "bests,1352,1590,2942"] {
        assert_eq!(Message::read(wrong), None);
    }
    for is_same_level in [true, false] {
        assert_eq!(Message::read(&Message::regenerated(is_same_level)), Some(Message::Regenerated(is_same_level)));
    }
    assert_eq!(Message::read("ended,2,10,0,0,0"), None);
    assert_eq!(Message::read("ended,1,-4,0,0,0"), None);
}

#[test]
fn each_scanned_attempt_reaches_the_window() {
    let ending = Ending { outcome: Outcome::Finished, frame: 90, time: 2960, part_one: Some(1362) };
    let ended = Ended { outcome: Outcome::Finished, time: Some(2960), part_one: Some(1362), reached: None };
    for path in [None, Some(4)] {
        let line = Scanned::found(958, path, &Message::ended(ending, None));
        assert_eq!(Scanned::read(&line), Some(Scanned::Found(Found { second: 958, path, ended })));
    }
    assert_eq!(Scanned::read(&Scanned::length(1173)), Some(Scanned::Length(1173)));
    assert_eq!(Scanned::read(&Scanned::reached(5)), Some(Scanned::Reached(5)));
    assert_eq!(Scanned::read(&Scanned::unread(240)), Some(Scanned::Unread(240)));
    assert_eq!(Scanned::read(Scanned::BUILDING_MAP), Some(Scanned::BuildingMap));
    assert_eq!(Scanned::read(Scanned::PROCESSING), Some(Scanned::Processing));
    let finish = Ending { outcome: Outcome::Finished, frame: 90, time: 2960, part_one: None };
    assert_eq!(Scanned::read(&Scanned::seen(&finish)), Some(Scanned::Seen(Outcome::Finished, 2960)));
    for wrong in ["", "found,1,0", "found,1,0,pause", "length,-1", "other,1"] {
        assert_eq!(Scanned::read(wrong), None);
    }
}

#[test]
fn typed_times_are_read_or_refused() {
    for (text, time) in [("29.86", 2986), (" 29.8 ", 2980), ("31", 3100), ("0.02", 2)] {
        assert_eq!(read_time(text), Some(time));
    }
    for nonsense in ["", "0", ".5", "29.", "29.864", "-3", "+3.00", "1e5", "29,86", "9999", "é"] {
        assert_eq!(read_time(nonsense), None, "{nonsense}");
    }
}

#[test]
fn settings_survive_being_saved() {
    let look = Look {
        width: 1080,
        screens: 9,
        one_line: true,
        icon_size: 48,
        corner_radius: 20,
        label_case: Case::Upper,
        label_style: [false, true, true],
        number_style: [true, true, false],
        font: "Comic Sans MS".to_owned(),
        label_color: [1, 2, 255],
        number_color: [3, 4, 5],
        accent_color: [6, 7, 8],
        background_color: [9, 10, 11],
        label_size: 21,
        number_size: 43,
        shown: [true, false, true, false],
        bests: [false, true, false, true],
        ..Look::default()
    };
    let config = Config {
        language: Some(Language::German),
        camera: "Cam Link 4K".to_owned(),
        shortest_attempt: 350,
        playback_speed: 25,
        watched: Some([
            Watched { listed: Some(Outcome::Failed), attempt: Some(342), ..Watched::default() },
            Watched { is_recording: true, file: Some("F:/Videos/a,b=c.mkv".into()), ..Watched::default() },
        ]),
        watch_from: (1, 3),
        area: Area::parse("250,0,500,1000"),
        ffmpeg: Some("C:/Tools/ffmpeg.exe".into()),
        personal_best: Some("F:/Videos/a=b.mkv".into()),
        recordings: Some("D:/Recordings".into()),
        against: Against::Attempt(74),
        bests: [Some(1320), None, None, Some(2986)],
        game_bests: Some([1352, 1590, 2942, 2972]),
        bests_from: Some(Origin::Saved),
        bests_since: 1_798_300_000,
        typed_at: [1_798_300_100, 0, 0, 1_798_300_200],
        old_game_bests: Some([1360, 1600, 2960, 2990]),
        look,
        set_up: true,
        regenerate_map: true,
        level: Some(3),
    };
    assert_eq!(Config::read(&config.write()), config);
    let mut raced = config.clone();
    raced.take_level(4, "ffmpeg=C:/Shared/ffmpeg.exe\nrecordings=C:/Shared\ncamera=Shared\nlevel=9\n");
    assert_eq!((&raced.ffmpeg, &raced.recordings), (&config.ffmpeg, &config.recordings));
    assert_eq!((raced.level, raced.bests, raced.game_bests, raced.personal_best.clone()), (Some(4), [None; 4], None, None));
    assert_eq!((&raced.camera, &raced.look), (&config.camera, &config.look));
    raced.take_level(3, &config.level_lines());
    assert_eq!(raced, Config { regenerate_map: false, ..config });
}

#[test]
fn a_shared_theme_cannot_carry_code() {
    let nasty =
        "font=x\"});alert(1);//\nlabel-color=#12345g\naccent-color=red;}\nwidth=999999999\nheight=-5\nnumber-size=1\nother=1";
    assert_eq!(Config::read(nasty).look, Look { width: 1920, number_size: 8, ..Look::default() });
    let sneaky = Look { font: "x\"});alert(1);//".to_owned(), ..Look::default() };
    assert!(!sneaky.script().contains("alert"));
}

#[test]
fn colors_with_odd_letters_are_refused() {
    assert_eq!(Config::read("label-color=#ééé").look, Look::default());
    assert_eq!(Config::read("label-color=#+1+1+1").look, Look::default());
}

#[test]
fn reports_and_commands_are_read_back() {
    assert_eq!(Message::read(Message::GONE), Some(Message::Gone));
    let counts = Counts { attempts: 12, failed: 11, finished: 1, best: Some(2986), played_seconds: 226 };
    let report = Report { status: Status::Counting, paused: true, counts };
    assert_eq!(Report::read(&report.line()), Some(report));
    assert_eq!(Report::read("report,9,0,0,0,0,0"), None);
    assert_eq!(Report::read("report,1,0"), None);
    assert_eq!(Command::read("nonsense"), None);
    let mut tally = Tally::default();
    for word in ["add,0,", "add,0,", "remove,0,", "add,1,", "pause"] {
        Command::read(word).unwrap().apply(&mut tally);
    }
    assert_eq!((tally.counts().failed, tally.counts().finished, tally.paused()), (1, 1, true));
    for command in [
        Command::Remove(Outcome::Finished, Some(2986)),
        Command::Add(Outcome::Failed, None),
        Command::StartOver,
        Command::Compare(Some(74)),
        Command::Compare(None),
        Command::Regenerate(true),
        Command::Regenerate(false),
    ] {
        assert_eq!(Command::read(&command.line()), Some(command));
    }
    assert_eq!(Command::read("remove,2,"), None);
}

#[test]
fn the_first_overlay_fits_its_numbers() {
    let look = Look::default();
    assert_eq!(look.clone().fitted(), look);
    assert!(look.run_fits());
}

#[test]
fn a_wide_overlay_shows_more_of_the_level() {
    let fitted = |width, screens| Look { width, screens, ..Look::default() }.fitted();
    for (look, screens) in [(fitted(300, 0), 2), (fitted(1080, 0), 8), (fitted(1080, 14), 14)] {
        assert_eq!(look.screens(), screens);
        let across = look.width as f32 / (look.map_scale(184.0) * 256.0);
        assert!((across - screens as f32).abs() < 0.1, "{across} screens across instead of {screens}");
    }
}

#[test]
fn one_line_keeps_a_full_width_overlay_short() {
    let sized = |one_line| Look { width: 1920, label_size: 20, number_size: 40, one_line, ..Look::default() }.fitted();
    let (bar, rows) = (sized(true), sized(false));
    assert_eq!((bar.columns(), rows.columns()), (8, 4));
    assert!(bar.run_fits());
    assert!((bar.map_scale(184.0) - rows.map_scale(184.0)).abs() < 0.001);
    assert!(bar.height <= 240 && bar.height < rows.height, "{} against {}", bar.height, rows.height);
}

#[test]
fn quick_resets_are_not_attempts() {
    let mut tally = Tally::default();
    Command::read(&Command::Shortest(200).line()).unwrap().apply(&mut tally);
    let ending = |outcome, time| Some(Ending { outcome, frame: 0, time, part_one: None });
    tally.advance(10, None, Some(140));
    assert_eq!(tally.counts().played_seconds, 0);
    for (frame, outcome, time) in [(20, Outcome::Failed, 198), (30, Outcome::Failed, 200), (40, Outcome::Finished, 150)] {
        tally.advance(frame, ending(outcome, time), None);
    }
    let counts = tally.counts();
    assert_eq!((counts.attempts, counts.failed, counts.finished), (2, 1, 1));
}

#[test]
fn an_overlay_saved_without_a_map_gets_room_for_one() {
    let look = Look::default();
    let saved = Look { height: 263, ..look.clone() };
    assert!(!saved.run_fits());
    assert_eq!(saved.with_room_for_level(), look);
    let chosen = Look { height: 400, ..look };
    assert_eq!(chosen.clone().with_room_for_level(), chosen);
}
