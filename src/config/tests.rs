// Тесты настроек: разбор config.ini (числа, цвета, слова, кодировки), запись файла и её эталон.
// Сети, реестра и папок пользователя не трогают — только временные папки.
use super::*;

// Обещание совместимости (к версии 1.0): любой config.ini, записанный прошлыми версиями,
// читается и дальше — новые ключи получают значения по умолчанию, лишние пропускаются.
#[test]
fn config_compat() {
    let dir = std::env::temp_dir().join(format!("hora-config-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("config.ini");

    // 1) всё, что пишет save(), читается обратно без потерь
    let c = Config {
        interval_min: 7,
        topics: "space,sea".into(),
        font: "Hora Pixel".into(),
        wall_mode: WallMode::Span,
        ui_lang: UiLang::En,
        update_check: false,
        folder: r"D:\Картинки; отпуск".into(),
        ..Config::default()
    };
    c.save(&p).unwrap();
    assert!(Config::try_load(&p).unwrap() == c, "save → load меняет настройки");

    // 2) файл самой первой версии (WallClock): старый ключ per_monitor, CRLF, комментарии,
    //    неизвестный ключ и ни одного из новых ключей
    let old = "; Настройки WallClock
[wallpaper]
source = folder
interval_min = 30
per_monitor = 1
something_removed = 5
[clock]
style = photo ; как на фото
";
    std::fs::write(&p, old).unwrap();
    let o = Config::try_load(&p).unwrap();
    let d = Config::default();
    assert_eq!(
        (o.source, o.interval_min, o.wall_mode, o.style),
        (Source::Folder, 30, WallMode::PerMonitor, Style::Photo)
    );
    assert!(o.font == d.font && o.update_check == d.update_check && o.ui_lang == d.ui_lang && o.schedule == d.schedule);

    // 3) сохранён Блокнотом в «Юникоде» (UTF-16 с меткой FF FE)
    let mut bytes = vec![0xFF, 0xFE];
    for u in "interval_min = 45
"
    .encode_utf16()
    {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    std::fs::write(&p, bytes).unwrap();
    assert_eq!(Config::try_load(&p).unwrap().interval_min, 45);

    let _ = std::fs::remove_dir_all(&dir);
}

// время суток по часу: границы, ночь через полночь, «0» у ночи, ошибки в файле
#[test]
fn slots() {
    let mut c = Config::default();
    let got: Vec<usize> = (0..24).map(|h| c.slot_at(h)).collect();
    assert_eq!(got, [3, 3, 3, 3, 3, 3, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 3]);
    c.schedule_hours = "7,11,17,0".into();
    assert_eq!(
        (c.slot_at(23), c.slot_at(0), c.slot_at(6), c.slot_at(7), c.slot_at(17)),
        (2, 3, 3, 0, 2)
    );
    c.schedule_hours = "12,6,18,23".into(); // не по порядку — берём обычные часы
    assert_eq!(c.slot_hours(), [6, 12, 18, 23]);
    c.schedule_hours = "a,b".into();
    assert_eq!(c.slot_hours(), [6, 12, 18, 23]);
    // расписание выключено — основные темы; у дня пусто — тоже основные
    c.schedule_hours = "6,12,18,23".into();
    c.topics = "cars".into();
    assert_eq!(c.topics_at(20), "cars");
    c.schedule = true;
    assert_eq!(c.topics_at(20), "sunset,sea,city");
    assert_eq!(c.topics_at(14), "cars");
    assert_eq!(c.topics_at(2), "space,dark,minimalism");
}

/// Чистая временная папка теста (в имени — номер процесса, чтобы параллельные запуски не мешали).
fn temp_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("hora-config-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn numbers_below_range_are_raised() {
    let c = Config::parse(
        "opacity = 5\nscale = 10\nanim_ms = 1\noffset_x = -500\noffset_y = -101\n\
         live_density = 0\nbackdrop_opacity = 1\nweather_scale = 5\nfavorites_mix = 0",
    );
    assert_eq!((c.opacity, c.scale, c.anim_ms), (10, 30, 150));
    assert_eq!((c.offset_x, c.offset_y), (-100, -100));
    assert_eq!((c.live_density, c.backdrop_opacity, c.weather_scale), (1, 10, 30));
    assert_eq!(c.favorites_mix, 0, "ноль у избранного — разрешённое «никогда»");
}

#[test]
fn numbers_above_range_are_lowered() {
    let c = Config::parse(
        "opacity = 500\nscale = 9999\nanim_ms = 99999\noffset_x = 500\noffset_y = 101\n\
         live_density = 9\nbackdrop_opacity = 250\nweather_scale = 1000\nfavorites_mix = 500",
    );
    assert_eq!((c.opacity, c.scale, c.anim_ms), (100, 300, 5000));
    assert_eq!((c.offset_x, c.offset_y), (100, 100));
    assert_eq!((c.live_density, c.backdrop_opacity, c.weather_scale), (3, 100, 300));
    assert_eq!(c.favorites_mix, 100);
    // число длиннее любого разумного — всё равно число, просто очень большое: тоже верхняя граница
    // (раньше такое считалось опечаткой и возвращало значение по умолчанию — одно правило проще)
    assert_eq!(Config::parse("scale = 99999999999999999999").scale, 300);
    assert_eq!(Config::parse("offset_x = 99999999999999999999").offset_x, 100);
    assert_eq!(Config::parse("offset_x = -99999999999999999999").offset_x, -100);
}

#[test]
fn numbers_inside_range_are_kept() {
    // сами границы — допустимые значения
    let lo = Config::parse(
        "opacity = 10\nscale = 30\nanim_ms = 150\noffset_x = -100\nlive_density = 1\nbackdrop_opacity = 10\nweather_scale = 30",
    );
    assert_eq!((lo.opacity, lo.scale, lo.anim_ms, lo.offset_x), (10, 30, 150, -100));
    assert_eq!((lo.live_density, lo.backdrop_opacity, lo.weather_scale), (1, 10, 30));
    let hi = Config::parse(
        "opacity = 100\nscale = 300\nanim_ms = 5000\noffset_y = 100\nlive_density = 3\nfavorites_mix = 100\nweather_scale = 300",
    );
    assert_eq!((hi.opacity, hi.scale, hi.anim_ms, hi.offset_y), (100, 300, 5000, 100));
    assert_eq!((hi.live_density, hi.favorites_mix, hi.weather_scale), (3, 100, 300));
    let mid = Config::parse(
        "opacity = 55\nscale = 120\nanim_ms = 400\noffset_x = 7\noffset_y = -12\nlive_density = 2\ninterval_min = 0\ncache_keep = 5",
    );
    assert_eq!(
        (mid.opacity, mid.scale, mid.anim_ms, mid.offset_x, mid.offset_y, mid.live_density),
        (55, 120, 400, 7, -12, 2)
    );
    assert_eq!((mid.interval_min, mid.cache_keep), (0, 5), "0 минут = менять только вручную");
}

#[test]
fn garbage_numbers_keep_defaults() {
    let d = Config::default();
    for bad in ["abc", "", "12.5", "1e3", "десять", "0x10", "7 штук", "+"] {
        let text = format!(
            "interval_min = {bad}\ncache_keep = {bad}\nfavorites_mix = {bad}\nanim_ms = {bad}\nopacity = {bad}\nscale = {bad}\n\
             backdrop_opacity = {bad}\nweather_scale = {bad}\nlive_density = {bad}\noffset_x = {bad}x\noffset_y = {bad}x"
        );
        let c = Config::parse(&text);
        assert_eq!(
            (c.interval_min, c.cache_keep, c.favorites_mix),
            (d.interval_min, d.cache_keep, d.favorites_mix),
            "«{bad}»"
        );
        assert_eq!((c.anim_ms, c.opacity, c.scale), (d.anim_ms, d.opacity, d.scale), "«{bad}»");
        assert_eq!(
            (c.backdrop_opacity, c.weather_scale, c.live_density),
            (d.backdrop_opacity, d.weather_scale, d.live_density),
            "«{bad}»"
        );
        assert_eq!((c.offset_x, c.offset_y), (d.offset_x, d.offset_y), "«{bad}»");
    }
    // опечатка не стирает то, что уже прочитано строкой выше
    assert_eq!(Config::parse("opacity = 40\nopacity = сорок").opacity, 40);
    assert_eq!(Config::parse("offset_y = 15\noffset_y = --").offset_y, 15);
}

#[test]
fn coordinates_must_be_real_places() {
    let c = Config::parse("weather_lat = 41.2995\nweather_lon = 69.2401");
    assert_eq!((c.weather_lat, c.weather_lon), (41.2995, 69.2401));
    let c = Config::parse("weather_lat = -90\nweather_lon = 180");
    assert_eq!((c.weather_lat, c.weather_lon), (-90.0, 180.0), "края карты допустимы");
    // за краем карты, «не число» и бесконечность — прежнее значение, а не зажатое
    for bad in ["91", "-90.5", "nan", "inf", "-inf", "север", ""] {
        let c = Config::parse(&format!("weather_lat = 10\nweather_lat = {bad}"));
        assert_eq!(c.weather_lat, 10.0, "широта «{bad}»");
    }
    for bad in ["181", "-180.1", "NaN", "infinity", "восток"] {
        let c = Config::parse(&format!("weather_lon = 20\nweather_lon = {bad}"));
        assert_eq!(c.weather_lon, 20.0, "долгота «{bad}»");
    }
}

#[test]
fn colors() {
    assert_eq!(Config::default().color, 0xFFFFFF);
    assert_eq!(Config::parse("color = auto").color, COLOR_AUTO);
    assert_eq!(Config::parse("color = AUTO").color, COLOR_AUTO);
    assert_eq!(Config::parse("color = #1A2B3C").color, 0x1A2B3C);
    assert_eq!(Config::parse("color = 1a2b3c").color, 0x1A2B3C, "без решётки и строчными");
    assert_eq!(Config::parse("color = 000000").color, 0);
    assert_eq!(
        Config::parse("color = #00FF00 ; зелёный").color,
        0x00FF00,
        "комментарий после цвета"
    );
    // лишние старшие цифры отбрасываются — иначе значение совпало бы с особым COLOR_AUTO
    assert_eq!(Config::parse("color = FF112233").color, 0x112233);
    assert_ne!(Config::parse("color = FF000000").color, COLOR_AUTO);
    // мусор не меняет цвет: ни цвет по умолчанию, ни уже прочитанный
    for bad in ["красный", "#", "", "#GG0000", "12 34 56", "0x112233", "automatic"] {
        assert_eq!(Config::parse(&format!("color = {bad}")).color, 0xFFFFFF, "«{bad}»");
        assert_eq!(Config::parse(&format!("color = 112233\ncolor = {bad}")).color, 0x112233, "«{bad}»");
    }
}

#[test]
fn short_colors_are_expanded() {
    // короткая запись, как в веб-страницах: каждая цифра повторяется
    assert_eq!(Config::parse("color = #FFF").color, 0xFFFFFF);
    assert_eq!(Config::parse("color = #000").color, 0x000000, "чёрный, а не цвет по умолчанию");
    assert_eq!(Config::parse("color = fa0").color, 0xFFAA00, "без решётки и строчными");
    assert_eq!(Config::parse("color = #1Af ; голубой").color, 0x11AAFF);
    // запись с прозрачностью (8 цифр) читается, как и раньше: прозрачность отбрасывается
    assert_eq!(Config::parse("color = #80112233").color, 0x112233);
    // любая другая длина — опечатка: цвет остаётся прежним (раньше «FFF» читалось как 0x000FFF,
    // а «12345» — как 0x012345, то есть получался цвет, которого никто не задумывал)
    for bad in [
        "F",
        "FF",
        "FFFF",
        "12345",
        "1234567",
        "123456789",
        "##FFF",
        "+FFFFF",
        "-FFFFF",
        "#FF F",
        "# FFF",
    ] {
        assert_eq!(Config::parse(&format!("color = {bad}")).color, 0xFFFFFF, "«{bad}»");
        assert_eq!(Config::parse(&format!("color = 112233\ncolor = {bad}")).color, 0x112233, "«{bad}»");
    }
    // после чтения цвет пишется в файл полной записью
    assert!(Config::parse("color = #fa0").to_ini().contains("\ncolor = FFAA00\n"));
}

#[test]
fn negative_numbers_go_to_the_lower_bound() {
    // Отрицательное число там, где минус не имеет смысла, — это число ниже нижней границы, как и
    // «opacity = 5»: поднимается до неё. (Раньше оно считалось опечаткой и возвращало значение
    // по умолчанию — «scale = -50» давало 100, а «scale = 5» давало 30.)
    let c = Config::parse(
        "interval_min = -5\ncache_keep = -1\nfavorites_mix = -20\nanim_ms = -900\nopacity = -5\nscale = -50\n\
         backdrop_opacity = -80\nweather_scale = -100\nlive_density = -2",
    );
    assert_eq!((c.interval_min, c.cache_keep, c.favorites_mix), (0, 0, 0));
    assert_eq!((c.anim_ms, c.opacity, c.scale), (150, 10, 30));
    assert_eq!((c.backdrop_opacity, c.weather_scale, c.live_density), (10, 30, 1));
    // «минус ноль» и число с плюсом — обычные числа
    let c = Config::parse("interval_min = -0\ncache_keep = +7\nscale = +150\noffset_x = +12");
    assert_eq!((c.interval_min, c.cache_keep, c.scale, c.offset_x), (0, 7, 150, 12));
    // а знак без цифр, два знака и пробел после знака — не числа
    for bad in ["-", "+", "--5", "+-5", "- 5", "5-"] {
        let c = Config::parse(&format!("scale = 140\nscale = {bad}\noffset_x = 9\noffset_x = {bad}"));
        assert_eq!((c.scale, c.offset_x), (140, 9), "«{bad}»");
    }
}

#[test]
fn interval_and_cache_have_upper_bounds() {
    // период — не длиннее 30 дней: дальше он переводится в секунды и миллисекунды, и с этим
    // пределом помещается в u32 даже в миллисекундах
    assert_eq!(INTERVAL_MAX_MIN, 43_200);
    assert!(INTERVAL_MAX_MIN.checked_mul(60 * 1000).is_some());
    for (text, want) in [
        ("43200", 43_200),
        ("43201", 43_200),
        ("4294967295", 43_200),
        ("99999999999999999999", 43_200),
        ("1440", 1440),
    ] {
        assert_eq!(Config::parse(&format!("interval_min = {text}")).interval_min, want, "{text}");
    }
    // кэш — не больше 100 000 картинок
    for (text, want) in [
        ("100000", 100_000),
        ("100001", 100_000),
        ("4294967295", 100_000),
        ("5000", 5000),
        ("0", 0),
    ] {
        assert_eq!(Config::parse(&format!("cache_keep = {text}")).cache_keep, want, "{text}");
    }
    // всё, что предлагает меню, в пределы укладывается
    assert!(crate::menu::INTERVALS.iter().all(|(min, _)| *min <= INTERVAL_MAX_MIN));
}

#[test]
fn source_hint_lists_every_source() {
    // в подсказке к source названы все варианты — в том числе favorites
    let text = Config::default().to_ini();
    let hint = text.lines().find(|l| l.starts_with("; откуда брать обои")).unwrap();
    for s in Source::ALL {
        assert!(hint.contains(&format!("{s} (")), "в подсказке нет «{s}»: {hint}");
    }
}

#[test]
fn bool_words() {
    for yes in ["1", "true", "yes", "on", "да", "TRUE", "Yes", "ON", "Да", "ДА"] {
        assert_eq!(parse_bool(yes), Some(true), "{yes}");
        // «paused» по умолчанию выключена — видно, что слово её включило
        assert!(Config::parse(&format!("paused = {yes}")).paused, "{yes}");
    }
    for no in ["0", "false", "no", "off", "нет", "FALSE", "No", "OFF", "Нет", "НЕТ"] {
        assert_eq!(parse_bool(no), Some(false), "{no}");
        // «clock» по умолчанию включены — видно, что слово их выключило
        assert!(!Config::parse(&format!("clock = {no}")).clock, "{no}");
    }
    // непонятное слово — не «нет», а «оставить как было»
    for bad in ["", "2", "-1", "maybe", "д", "yep", "вкл", "t r u e"] {
        assert_eq!(parse_bool(bad), None, "«{bad}»");
        let c = Config::parse(&format!("paused = {bad}\nclock = {bad}\nshadow = {bad}\nweather = {bad}"));
        assert!(!c.paused && c.clock && c.shadow && c.weather, "«{bad}»");
        assert!(Config::parse(&format!("paused = да\npaused = {bad}")).paused, "«{bad}» после «да»");
    }
    assert_eq!((b(true), b(false)), ("1", "0"), "в файл пишутся 1 и 0");
}

#[test]
fn every_bool_key_is_read() {
    // у каждого выключателя значение, обратное значению по умолчанию: пропущенный ключ сразу виден
    let d = Config::default();
    let flip = |v: bool| if v { "нет" } else { "да" };
    let text = format!(
        "paused = {}\nschedule = {}\nclock = {}\nseconds = {}\npixel_glow = {}\nblink_colon = {}\nshadow = {}\nupdate_check = {}\n\
         hotkeys = {}\nweather = {}\nlive_battery = {}\nvideo_rotate = {}",
        flip(d.paused),
        flip(d.schedule),
        flip(d.clock),
        flip(d.seconds),
        flip(d.pixel_glow),
        flip(d.blink_colon),
        flip(d.shadow),
        flip(d.update_check),
        flip(d.hotkeys),
        flip(d.weather),
        flip(d.live_battery),
        flip(d.video_rotate)
    );
    let c = Config::parse(&text);
    assert!(c.paused != d.paused && c.schedule != d.schedule && c.clock != d.clock && c.seconds != d.seconds);
    assert!(c.pixel_glow != d.pixel_glow && c.blink_colon != d.blink_colon && c.shadow != d.shadow && c.update_check != d.update_check);
    assert!(c.hotkeys != d.hotkeys && c.weather != d.weather && c.live_battery != d.live_battery && c.video_rotate != d.video_rotate);
}

#[test]
fn trailing_comment_is_cut_for_plain_keys() {
    let c = Config::parse(
        "style = photo ; как на фото\ninterval_min = 15 ; минут\npaused = да ; пауза\nhotkey_next = Ctrl+Alt+N ; следующие\n\
         topics = space, sea ; темы\nsource = BOTH ;\nopacity = 70    ; с отступом\nposition = top-left ; a ; b",
    );
    assert_eq!((c.style, c.interval_min, c.paused), (Style::Photo, 15, true));
    assert_eq!(
        (c.hotkey_next.as_str(), c.topics.as_str(), c.source),
        ("Ctrl+Alt+N", "space,sea", Source::Both)
    );
    assert_eq!((c.opacity, c.position), (70, Position::TopLeft), "режется по первому « ;»");
    // «;» без пробела перед ним — часть значения, а не комментарий
    assert_eq!(Config::parse("hotkey_next = Win+Alt+;").hotkey_next, "Win+Alt+;");
    assert_eq!(Config::parse("top_range = 1M;x").top_range, "1M;x");
    // «#» в конце строки комментарием не считается (только в начале)
    assert_eq!(Config::parse("top_range = 1w # неделя").top_range, "1w # неделя");
}

#[test]
fn trailing_comment_is_kept_for_free_text() {
    // в путях, запросах, названиях городов и шрифтов « ;» может быть частью самого значения
    let c = Config::parse(
        "folder = D:\\Картинки ; отпуск\nquery = nature ; dark\nweather_city = Ташкент ; центр\nfont = Font ; One\nfont2 = Font ; Two\n\
         video_folder = E:\\Видео ; лето\nvideo = C:\\v\\a ; b.mp4",
    );
    assert_eq!(c.folder, r"D:\Картинки ; отпуск");
    assert_eq!(c.query, "nature ; dark");
    assert_eq!(c.weather_city, "Ташкент ; центр");
    assert_eq!((c.font.as_str(), c.font2.as_str()), ("Font ; One", "Font ; Two"));
    assert_eq!((c.video_folder.as_str(), c.video.as_str()), (r"E:\Видео ; лето", r"C:\v\a ; b.mp4"));
    // пробелы по краям обрезаются и у них, регистр букв сохраняется
    assert_eq!(Config::parse("folder =    C:\\My Walls   ").folder, r"C:\My Walls");
    assert_eq!(Config::parse("QUERY = Dark Forest").query, "Dark Forest");
}

#[test]
fn unknown_choice_falls_back_to_default() {
    assert_eq!(Config::default().ui_lang, UiLang::Auto);
    let langs = [
        ("ru", UiLang::Ru),
        ("EN", UiLang::En),
        ("Auto", UiLang::Auto),
        ("de", UiLang::Auto),
        ("", UiLang::Auto),
        ("русский", UiLang::Auto),
        ("ru-RU", UiLang::Auto),
    ];
    for (text, want) in langs {
        assert_eq!(Config::parse(&format!("ui_lang = {text}")).ui_lang, want, "ui_lang «{text}»");
    }
    assert_eq!(Config::default().live, LiveMode::Off);
    let modes = [
        ("effects", LiveMode::Effects),
        ("VIDEO", LiveMode::Video),
        ("Off", LiveMode::Off),
        ("movie", LiveMode::Off),
        ("", LiveMode::Off),
        ("1", LiveMode::Off),
        ("on", LiveMode::Off),
    ];
    for (text, want) in modes {
        assert_eq!(Config::parse(&format!("live = {text}")).live, want, "live «{text}»");
    }
    // здесь, в отличие от чисел, неизвестное слово не «оставляет как было», а возвращает к умолчанию
    assert_eq!(Config::parse("ui_lang = en\nui_lang = xx").ui_lang, UiLang::Auto);
    assert_eq!(Config::parse("live = video\nlive = xx").live, LiveMode::Off);
}

/// Проверка одной настройки-перечисления: ключ в файле, все её варианты и как её прочитать и поставить.
fn check_choice<T>(key: &str, all: &[T], get: fn(&Config) -> T, set: fn(&mut Config, T))
where
    T: Copy + PartialEq + std::fmt::Debug + std::fmt::Display + Default,
{
    for &v in all {
        let word = v.to_string();
        // чтение: слово из файла — в любом регистре, с пробелами и с комментарием после него
        for text in [
            format!("{key} = {word}"),
            format!("{} =   {}  ", key.to_uppercase(), word.to_uppercase()),
            format!("{key} = {word} ; пояснение"),
        ] {
            assert_eq!(get(&Config::parse(&text)), v, "«{text}»");
        }
        // запись: тем же словом, одной строкой «ключ = слово»
        let mut c = Config::default();
        set(&mut c, v);
        let text = c.to_ini();
        let lines: Vec<&str> = text.lines().filter(|l| l.starts_with(&format!("{key} = "))).collect();
        assert_eq!(lines, [format!("{key} = {word}")], "{key}: как записан вариант {v:?}");
        // и обратно читается то же самое, остальные настройки не задеты
        assert!(Config::parse(&text) == c, "{key} = {word}: запись → чтение меняет настройки");
    }
    // Незнакомое слово — вариант «для незнакомых» (Default перечисления), даже если строкой выше
    // стояло верное: слово не «пропускается», а читается как этот вариант. И в файл потом пишется он.
    let fallback = T::default();
    for bad in ["чушь", "", "?", "0", "yes", "auto1", "x y"] {
        for before in all {
            let c = Config::parse(&format!("{key} = {before}\n{key} = {bad}"));
            assert_eq!(get(&c), fallback, "{key}: «{bad}» после «{before}»");
            assert!(
                c.to_ini().contains(&format!("\n{key} = {fallback}\n")),
                "{key}: «{bad}» в файл не возвращается"
            );
        }
    }
}

// Каждое значение каждого перечисления читается из файла и пишется в файл одним и тем же словом;
// неизвестное слово читается как вариант «для незнакомых».
#[test]
fn every_choice_reads_and_writes_its_word() {
    check_choice("source", Source::ALL, |c| c.source, |c, v| c.source = v);
    check_choice("wall_mode", WallMode::ALL, |c| c.wall_mode, |c, v| c.wall_mode = v);
    check_choice("sorting", Sorting::ALL, |c| c.sorting, |c, v| c.sorting = v);
    check_choice("fit", WallFit::ALL, |c| c.fit, |c, v| c.fit = v);
    check_choice("anim", WallAnim::ALL, |c| c.anim, |c, v| c.anim = v);
    check_choice("clock_monitor", MonitorChoice::ALL, |c| c.clock_monitor, |c, v| c.clock_monitor = v);
    check_choice("style", Style::ALL, |c| c.style, |c, v| c.style = v);
    check_choice("position", Position::ALL, |c| c.position, |c, v| c.position = v);
    check_choice("lang", Lang::ALL, |c| c.lang, |c, v| c.lang = v);
    check_choice("time_format", TimeFormat::ALL, |c| c.time_format, |c, v| c.time_format = v);
    check_choice("backdrop", Backdrop::ALL, |c| c.backdrop, |c, v| c.backdrop = v);
    check_choice("ui_theme", UiTheme::ALL, |c| c.ui_theme, |c, v| c.ui_theme = v);
    check_choice("ui_lang", UiLang::ALL, |c| c.ui_lang, |c, v| c.ui_lang = v);
    check_choice(
        "weather_position",
        Position::ALL,
        |c| c.weather_position,
        |c, v| c.weather_position = v,
    );
    check_choice(
        "weather_monitor",
        MonitorChoice::ALL,
        |c| c.weather_monitor,
        |c, v| c.weather_monitor = v,
    );
    check_choice("live", LiveMode::ALL, |c| c.live, |c, v| c.live = v);
    check_choice("live_effect", LiveEffect::ALL, |c| c.live_effect, |c, v| c.live_effect = v);
    check_choice("video_source", VideoSource::ALL, |c| c.video_source, |c, v| c.video_source = v);
}

// Какой именно вариант получает незнакомое слово — у каждой настройки свой, и это не всегда значение
// свежей установки: так программа вела себя, когда слова хранились строками (незнакомое слово
// не подходило ни под одну проверку в коде и попадало в «остальное»).
#[test]
fn unknown_words_behave_as_before() {
    let c = Config::parse(
        "source = web\nwall_mode = each\nsorting = top\nfit = cover\nanim = dissolve\nclock_monitor = third\nstyle = fancy\n\
         lang = de\ntime_format = 25\nbackdrop = yes\nui_theme = black\nui_lang = de\nweather_monitor = none\nlive = on\n\
         live_effect = fog\nvideo_source = steam\nposition = nowhere\nweather_position = nowhere",
    );
    assert_eq!(
        (c.source, c.wall_mode, c.sorting, c.fit),
        (Source::Wallhaven, WallMode::Same, Sorting::Toplist, WallFit::Fill)
    );
    // анимация: по умолчанию растворение, но незнакомое слово всегда значило «без анимации»
    assert_eq!((Config::default().anim, c.anim), (WallAnim::Fade, WallAnim::None));
    assert_eq!(
        (c.clock_monitor, c.weather_monitor),
        (MonitorChoice::Primary, MonitorChoice::Primary)
    );
    assert_eq!((c.style, c.time_format, c.backdrop), (Style::Hero, TimeFormat::Auto, Backdrop::Off));
    // язык часов: всё, что не «en», — русский, какой бы язык ни был у Windows
    assert_eq!(c.lang, Lang::Ru);
    assert_eq!((c.ui_theme, c.ui_lang), (UiTheme::Auto, UiLang::Auto));
    assert_eq!(
        (c.live, c.live_effect, c.video_source),
        (LiveMode::Off, LiveEffect::Snow, VideoSource::Both)
    );
    // место: у погоды по умолчанию правый верхний угол, но незнакомое слово — по центру
    assert_eq!((c.position, c.weather_position), (Position::Center, Position::Center));
    assert_eq!(Config::default().weather_position, Position::TopRight);
    // слово места с опечаткой раньше понималось по частям — понимается и теперь
    let c = Config::parse("position = TopLeft\nweather_position = bottom_right");
    assert_eq!((c.position, c.weather_position), (Position::TopLeft, Position::BottomRight));
}

#[test]
fn lines_that_are_not_settings_are_skipped() {
    let text = "; комментарий\n# тоже комментарий\n[clock]\n\n   \nпросто слова без знака равно\n= значение без ключа\n\
                no_such_key = 5\n  Scale  =  150  \nSTYLE = Pixel\nquery = a=b=c\n\u{feff}opacity = 60";
    let c = Config::parse(text);
    assert_eq!(
        (c.scale, c.style),
        (150, Style::Pixel),
        "имя ключа — в любом регистре и с пробелами вокруг"
    );
    assert_eq!(c.query, "a=b=c", "значение — всё после первого «=»");
    assert_eq!(c.opacity, 60, "метка порядка байтов в начале строки не мешает");
    // всё остальное — как по умолчанию
    let d = Config {
        scale: 150,
        style: Style::Pixel,
        query: "a=b=c".into(),
        opacity: 60,
        ..Config::default()
    };
    assert!(c == d);
    assert!(Config::parse("") == Config::default());
    // закомментированная настройка не действует
    assert_eq!(Config::parse(";scale = 200\n#scale = 250").scale, Config::default().scale);
}

#[test]
fn values_are_normalized() {
    let c = Config::parse(
        "source = Folder\nwall_mode = SPAN\ntopics = Space, Sea ,  Cars\ntopics_morning = A , b\ntopics_day = C\ntopics_evening = D\n\
         topics_night = E , F\nschedule_hours = 7, 11 , 17, 0\nfit = FIT\nanim = Slide\nclock_monitor = ALL\nposition = Top-Left\n\
         lang = EN\ntime_format = AUTO\nbackdrop = On\nui_theme = Dark\nweather_position = Bottom\nweather_monitor = Second\n\
         live_effect = RAIN\nvideo_source = WE\nsorting = Random",
    );
    assert_eq!(
        (c.source, c.wall_mode, c.topics.as_str()),
        (Source::Folder, WallMode::Span, "space,sea,cars")
    );
    assert_eq!(c.topics_slot, ["a,b", "c", "d", "e,f"]);
    assert_eq!((c.schedule_hours.as_str(), c.slot_hours()), ("7,11,17,0", [7, 11, 17, 24]));
    assert_eq!(
        (c.fit, c.anim, c.clock_monitor, c.position),
        (WallFit::Fit, WallAnim::Slide, MonitorChoice::All, Position::TopLeft)
    );
    assert_eq!(
        (c.lang, c.time_format, c.backdrop, c.ui_theme),
        (Lang::En, TimeFormat::Auto, Backdrop::On, UiTheme::Dark)
    );
    assert_eq!((c.weather_position, c.weather_monitor), (Position::Bottom, MonitorChoice::Second));
    assert_eq!(
        (c.live_effect, c.video_source, c.sorting),
        (LiveEffect::Rain, VideoSource::We, Sorting::Random)
    );
    // старый ключ прошлых версий: «1» включает разные обои на мониторах, «0» ничего не трогает
    assert_eq!(Config::parse("per_monitor = 1").wall_mode, WallMode::PerMonitor);
    assert_eq!(Config::parse("wall_mode = span\nper_monitor = 0").wall_mode, WallMode::Span);
}

#[test]
fn empty_or_missing_file_is_none() {
    let dir = temp_dir("empty");
    let p = dir.join("config.ini");
    assert!(Config::try_load(&p).is_none(), "файла нет");
    assert!(Config::load(&p) == Config::default(), "load при этом даёт настройки по умолчанию");
    std::fs::write(&p, "").unwrap();
    assert!(Config::try_load(&p).is_none(), "пустой файл");
    std::fs::write(&p, " \r\n\t\r\n   \n").unwrap();
    assert!(Config::try_load(&p).is_none(), "только пробелы и переводы строк");
    assert!(Config::try_load(&dir).is_none(), "папка вместо файла");
    // файл из одних комментариев — не пустой: это просто «всё по умолчанию»
    std::fs::write(&p, "; пока ничего\r\n").unwrap();
    assert!(Config::try_load(&p).unwrap() == Config::default());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn file_encodings() {
    let dir = temp_dir("encodings");
    let p = dir.join("config.ini");
    let text = "weather_city = Ташкент\r\nscale = 140\r\n";
    // UTF-8 как есть и с меткой в начале (так сохраняют некоторые редакторы)
    std::fs::write(&p, text).unwrap();
    let plain = Config::try_load(&p).unwrap();
    assert_eq!((plain.weather_city.as_str(), plain.scale), ("Ташкент", 140));
    std::fs::write(&p, [&[0xEF, 0xBB, 0xBF][..], text.as_bytes()].concat()).unwrap();
    assert!(Config::try_load(&p).unwrap() == plain, "UTF-8 с меткой");
    // «Юникод» Блокнота: UTF-16 с меткой FF FE
    let utf16: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    std::fs::write(&p, utf16).unwrap();
    assert!(Config::try_load(&p).unwrap() == plain, "UTF-16");
    // битые байты в одной строке не мешают прочитать соседние
    std::fs::write(&p, [&b"font = \xFF\xFE\xFD\r\nscale = 140\r\n"[..]].concat()).unwrap();
    assert_eq!(Config::try_load(&p).unwrap().scale, 140);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn time_format() {
    let cfg = |time_format: TimeFormat, lang: Lang| Config {
        time_format,
        lang,
        ..Config::default()
    };
    assert!(cfg(TimeFormat::H24, Lang::En).is_24h() && cfg(TimeFormat::H24, Lang::Ru).is_24h());
    assert!(!cfg(TimeFormat::H12, Lang::En).is_24h() && !cfg(TimeFormat::H12, Lang::Ru).is_24h());
    // auto: по языку часов — по-английски 12 часов, иначе 24
    assert!(cfg(TimeFormat::Auto, Lang::Ru).is_24h());
    assert!(!cfg(TimeFormat::Auto, Lang::En).is_24h());
    // непонятное слово в файле — как auto
    assert!(Config::parse("lang = ru\ntime_format = 25").is_24h() && !Config::parse("lang = en\ntime_format =").is_24h());
}

#[test]
fn blinking_and_redraw_rate() {
    let cfg = |style: Style, blink_colon: bool, seconds: bool| Config {
        style,
        blink_colon,
        seconds,
        ..Config::default()
    };
    // мигает только в пиксельных стилях и только если включено
    assert!(cfg(Style::Pixel, true, false).blinking() && cfg(Style::Block, true, false).blinking());
    assert!(!cfg(Style::Pixel, false, false).blinking() && !cfg(Style::Block, false, false).blinking());
    for &style in Style::ALL {
        if !matches!(style, Style::Pixel | Style::Block) {
            assert!(!cfg(style, true, false).blinking(), "{style}");
        }
    }
    // раз в секунду перерисовываем, если есть что менять каждую секунду: секунды или мигание
    assert!(cfg(Style::Hero, false, true).every_second(), "секунды");
    assert!(cfg(Style::Pixel, true, false).every_second(), "мигание");
    assert!(cfg(Style::Block, true, true).every_second());
    assert!(
        !cfg(Style::Hero, true, false).every_second(),
        "мигание в обычном стиле не включается"
    );
    assert!(!cfg(Style::Pixel, false, false).every_second());
    assert!(!Config::default().every_second(), "по умолчанию — раз в минуту");
}

#[test]
fn clean_removes_control_characters() {
    assert_eq!(Config::clean("a\r\nb\tc\u{7}d\0e\u{1b}f\u{7f}g\u{85}h"), "abcdefgh");
    // обычный текст не страдает: пробелы, кириллица, знаки, эмодзи
    let ok = r"D:\Мои обои; отпуск = 2024 [лето] 😀";
    assert_eq!(Config::clean(ok), ok);
    assert_eq!(Config::clean(""), "");
}

#[test]
fn line_break_in_value_does_not_break_file() {
    let dir = temp_dir("clean");
    let p = dir.join("config.ini");
    // значение с переводом строки (например, вставили из буфера): без чистки вторая половина
    // стала бы отдельной строкой файла и подменила другую настройку
    let c = Config {
        folder: r"D:\Обои".into(),
        query: "nature\r\nfolder = C:\\чужая".into(),
        weather_city: "Таш\nкент".into(),
        font: "Bahn\tschrift".into(),
        video: "a\u{0}b.mp4\nscale = 300".into(),
        hotkey_next: "Win+Alt+N\nopacity = 10".into(),
        ..Config::default()
    };
    c.save(&p).unwrap();
    let got = Config::try_load(&p).unwrap();
    // прочиталось то же самое, только без управляющих символов; чужие ключи не задеты
    let want = Config {
        query: "naturefolder = C:\\чужая".into(),
        weather_city: "Ташкент".into(),
        font: "Bahnschrift".into(),
        video: "ab.mp4scale = 300".into(),
        hotkey_next: "Win+Alt+Nopacity = 10".into(),
        ..c.clone()
    };
    assert!(got == want);
    assert_eq!((got.folder.as_str(), got.scale, got.opacity), (r"D:\Обои", 100, 100));
    // и в самом файле каждая настройка по-прежнему на одной строке
    let text = std::fs::read_to_string(&p).unwrap();
    for key in ["folder = ", "scale = ", "opacity = "] {
        assert_eq!(text.lines().filter(|l| l.starts_with(key)).count(), 1, "{key}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saved_file_layout() {
    let dir = temp_dir("layout");
    let p = dir.join("config.ini");
    Config::default().save(&p).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.starts_with("; Настройки Hora."), "шапка с нынешним именем программы");
    assert!(!text.contains("WallClock"), "старого имени в файле нет");
    // переводы строк — как принято в Windows (иначе старый Блокнот показал бы всё одной строкой)
    assert_eq!(text.matches("\r\n").count(), text.matches('\n').count());
    assert!(!text.contains("\r\r"));
    // пишем через временный файл и переименование: рядом ничего не остаётся
    let names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["config.ini"]);
    // настройки по умолчанию читаются обратно без изменений; повторная запись даёт тот же файл
    let back = Config::try_load(&p).unwrap();
    assert!(back == Config::default());
    back.save(&p).unwrap();
    assert_eq!(std::fs::read_to_string(&p).unwrap(), text);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Настройки, у которых изменено каждое поле (для проверки записи и чтения).
/// Поля перечислены все, без «..Config::default()»: новое поле не даст тестам собраться,
/// пока его сюда не добавят.
fn all_changed() -> Config {
    Config {
        source: Source::Both,
        interval_min: 45,
        paused: true,
        wall_mode: WallMode::Span,
        folder: r"D:\Мои обои; лето".into(),
        topics: "space,sea".into(),
        schedule: true,
        schedule_hours: "5,11,17,22".into(),
        topics_slot: ["forest".into(), "city".into(), "sunset".into(), "dark".into()],
        query: "Dark Forest ; fog".into(),
        sorting: Sorting::Random,
        top_range: "1w".into(),
        categories: "110".into(),
        atleast: "2560x1440".into(),
        ratios: "21x9".into(),
        fit: WallFit::Fit,
        cache_keep: 12,
        favorites_mix: 35,
        anim: WallAnim::Slide,
        anim_ms: 1200,
        clock: false,
        clock_monitor: MonitorChoice::All,
        style: Style::Pixel,
        font: "Russo One".into(),
        font2: "Georgia".into(),
        color: 0x1A2B3C,
        opacity: 80,
        scale: 150,
        position: Position::BottomRight,
        offset_x: 12,
        offset_y: -30,
        seconds: true,
        pixel_glow: false,
        blink_colon: true,
        lang: Lang::En,
        time_format: TimeFormat::H12,
        shadow: false,
        backdrop: Backdrop::Auto,
        backdrop_opacity: 55,
        ui_theme: UiTheme::Dark,
        ui_lang: UiLang::En,
        update_check: false,
        hotkeys: false,
        hotkey_next: "Ctrl+Alt+1".into(),
        hotkey_fav: "Ctrl+Alt+2".into(),
        hotkey_open: "Ctrl+Alt+3".into(),
        hotkey_ban: "Ctrl+Alt+4".into(),
        halo: false, // не настройка — в файл не пишется
        weather: false,
        weather_city: "Ташкент".into(),
        weather_lat: 41.2995,
        weather_lon: -69.2401,
        weather_position: Position::BottomLeft,
        weather_monitor: MonitorChoice::Second,
        weather_scale: 130,
        live: LiveMode::Video,
        live_effect: LiveEffect::Rain,
        live_density: 3,
        live_battery: false,
        video_source: VideoSource::Folder,
        video_folder: r"E:\Видео".into(),
        video: r"E:\Видео\море.mp4".into(),
        video_rotate: false,
    }
}

#[test]
fn every_setting_survives_save_and_load() {
    // У каждой настройки значение не по умолчанию: забытый в save() или в разборе ключ сразу виден.
    let c = all_changed();
    let dir = temp_dir("all");
    let p = dir.join("config.ini");
    c.save(&p).unwrap();
    let got = Config::try_load(&p).unwrap();
    // при расхождении сравниваем файлы: по разнице строк видно, какая именно настройка потерялась
    if got != c {
        let q = dir.join("again.ini");
        got.save(&q).unwrap();
        let (a, b) = (std::fs::read_to_string(&p).unwrap(), std::fs::read_to_string(&q).unwrap());
        let changed = a.lines().zip(b.lines()).filter(|(x, y)| x != y);
        let diff: Vec<String> = changed.map(|(x, y)| format!("записано «{x}», прочитано «{y}»")).collect();
        panic!("save → load меняет настройки: {diff:?}");
    }
    // цвет «авто» — отдельное слово в файле
    let auto = Config { color: COLOR_AUTO, ..c };
    auto.save(&p).unwrap();
    assert!(std::fs::read_to_string(&p).unwrap().contains("\r\ncolor = auto\r\n"));
    assert!(Config::try_load(&p).unwrap() == auto);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Сверка с эталоном: при расхождении показывает первую отличающуюся строку, а не две простыни текста.
fn assert_same_text(got: &str, want: &str, what: &str) {
    // эталон лежит в репозитории с простыми переводами строк; на случай, если git их поменяет, выравниваем
    let want = want.replace("\r\n", "\n");
    if got == want {
        return;
    }
    let (mut g, mut w) = (got.lines(), want.lines());
    for n in 1.. {
        match (g.next(), w.next()) {
            (Some(a), Some(b)) if a == b => {}
            (None, None) => panic!("{what}: строки те же, отличается только конец файла"),
            (a, b) => panic!("{what}: строка {n} — записано {a:?}, в эталоне {b:?}"),
        }
    }
}

// Эталон файла: текст config.ini побайтно тот же, что писала программа до разбиения to_ini() на
// разделы (эталоны сняты с прежнего кода). Единственное намеренное отличие от прежнего текста —
// слово favorites в подсказке к source. Меняется шаблон файла — эталон обновляют осознанно,
// вместе с ним: файл правят руками, и случайно «уехавшая» строка сбила бы людей с толку.
#[test]
fn saved_text_matches_the_golden_files() {
    // язык часов по умолчанию зависит от языка Windows — в эталоне он закреплён
    let default = Config {
        lang: Lang::Ru,
        ..Config::default()
    };
    assert_same_text(&default.to_ini(), include_str!("golden_default.ini"), "настройки по умолчанию");
    assert_same_text(&all_changed().to_ini(), include_str!("golden_all.ini"), "все настройки изменены");
}
