use super::*;

/// Временная папка теста: своя у каждого теста и процесса; удаляется, когда тест закончился.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("hora-bg-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Точка проверочной картинки в том виде, в каком её отдаёт read_rect (0x00RRGGBB):
/// по цвету сразу видно, из какого она столбца и строки.
fn dot(x: i32, y: i32) -> u32 {
    (((x * 16 + y) as u32) << 16) | ((y as u32) << 8) | x as u32
}

/// Точки проверочной картинки w×h так, как они лежат в файле (синий, зелёный, красный, запасной).
fn sample(w: i32, h: i32) -> Vec<u8> {
    let mut px = Vec::new();
    for y in 0..h {
        for x in 0..w {
            px.extend_from_slice(&[x as u8, y as u8, (x * 16 + y) as u8, 0xAA]);
        }
    }
    px
}

/// Файл фона 5×4 с проверочной картинкой.
fn sample_file(dir: &TempDir) -> PathBuf {
    let file = dir.path().join("bg-0.raw");
    write_raw(&file, 5, 4, &sample(5, 4)).unwrap();
    file
}

/// Одноцветная картинка w×h в файле фона.
fn solid_file(dir: &TempDir, w: i32, h: i32, (r, g, b): (u8, u8, u8)) -> PathBuf {
    let file = dir.path().join("solid.raw");
    let px: Vec<u8> = (0..w * h).flat_map(|_| [b, g, r, 0]).collect();
    write_raw(&file, w, h, &px).unwrap();
    file
}

#[test]
fn read_rect_returns_what_was_written() {
    let dir = TempDir::new("roundtrip");
    let file = sample_file(&dir);
    assert!(valid_file(&file));
    let mut out = vec![0u32; 20];
    assert!(read_rect(&file, 0, 0, 5, 4, &mut out));
    for y in 0..4 {
        for x in 0..5 {
            // запасной байт (0xAA в файле) наружу не выходит — старший байт всегда 0
            assert_eq!(out[(y * 5 + x) as usize], dot(x, y), "точка {x},{y}");
        }
    }
}

#[test]
fn read_rect_reads_a_strip_from_the_middle() {
    let dir = TempDir::new("strip");
    let file = sample_file(&dir);
    let mut out = vec![0u32; 6];
    assert!(read_rect(&file, 1, 2, 3, 2, &mut out));
    assert_eq!(out, [dot(1, 2), dot(2, 2), dot(3, 2), dot(1, 3), dot(2, 3), dot(3, 3)]);
}

#[test]
fn read_rect_repeats_edge_pixels_beyond_the_picture() {
    let dir = TempDir::new("edges");
    let file = sample_file(&dir);
    // вылезли влево на 2 и вверх на 1: слева повторяется первый столбец, сверху — первая строка
    let mut out = vec![0u32; 12];
    assert!(read_rect(&file, -2, -1, 4, 3, &mut out));
    assert_eq!(out[..4], [dot(0, 0), dot(0, 0), dot(0, 0), dot(1, 0)]);
    assert_eq!(out[4..8], [dot(0, 0), dot(0, 0), dot(0, 0), dot(1, 0)]);
    assert_eq!(out[8..], [dot(0, 1), dot(0, 1), dot(0, 1), dot(1, 1)]);
    // вылезли вправо на 2 и вниз на 2: справа повторяется последний столбец, снизу — последняя строка
    let mut out = vec![0u32; 12];
    assert!(read_rect(&file, 3, 3, 4, 3, &mut out));
    for row in out.chunks(4) {
        assert_eq!(row, [dot(3, 3), dot(4, 3), dot(4, 3), dot(4, 3)]);
    }
}

#[test]
fn read_rect_entirely_outside_is_filled_with_zeros() {
    let dir = TempDir::new("outside");
    let file = sample_file(&dir);
    for x in [5, 100, -3, -100] {
        // буфер длиннее нужного: обнуляется только прямоугольник, хвост не трогаем
        let mut out = vec![7u32; 8];
        assert!(read_rect(&file, x, 0, 3, 2, &mut out), "x = {x}");
        assert_eq!(out, [0, 0, 0, 0, 0, 0, 7, 7], "x = {x}");
    }
}

#[test]
fn read_rect_rejects_impossible_requests() {
    let dir = TempDir::new("requests");
    let file = sample_file(&dir);
    let mut out = vec![0u32; 20];
    assert!(!read_rect(&file, 0, 0, 0, 4, &mut out), "нулевая ширина");
    assert!(!read_rect(&file, 0, 0, 5, -1, &mut out), "отрицательная высота");
    assert!(!read_rect(&file, 0, 0, 5, 5, &mut out), "буфер меньше прямоугольника");
    assert!(
        !read_rect(&file, 0, 0, i32::MAX, i32::MAX, &mut out),
        "огромный прямоугольник не переполняет счёт"
    );
    assert!(!read_rect(&dir.path().join("нет.raw"), 0, 0, 5, 4, &mut out), "файла нет");
}

#[test]
fn broken_files_are_refused_everywhere() {
    let dir = TempDir::new("broken");
    let good = sample(5, 4);
    let header = |magic: &[u8; 4], w: i32, h: i32| -> Vec<u8> {
        let mut v = magic.to_vec();
        v.extend_from_slice(&w.to_le_bytes());
        v.extend_from_slice(&h.to_le_bytes());
        v
    };
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("чужая подпись", [header(b"WCBX", 5, 4), good.clone()].concat()),
        ("обрезанные точки", [header(MAGIC, 5, 4), good[..good.len() / 2].to_vec()].concat()),
        (
            "не хватает одного байта",
            [header(MAGIC, 5, 4), good[..good.len() - 1].to_vec()].concat(),
        ),
        ("обрезанный заголовок", header(MAGIC, 5, 4)[..8].to_vec()),
        ("пустой файл", Vec::new()),
        ("нулевая ширина", [header(MAGIC, 0, 4), good.clone()].concat()),
        ("отрицательная высота", [header(MAGIC, 5, -4), good.clone()].concat()),
        ("неправдоподобный размер", [header(MAGIC, 40000, 4), good.clone()].concat()),
    ];
    for (name, bytes) in cases {
        let file = dir.path().join("bad.raw");
        std::fs::write(&file, bytes).unwrap();
        let mut out = vec![0u32; 20];
        assert!(!valid_file(&file), "{name}: valid_file");
        assert!(!read_rect(&file, 0, 0, 5, 4, &mut out), "{name}: read_rect");
        assert!(thumbnail(&file, 2, 2).is_none(), "{name}: thumbnail");
        assert!(luma_split(&file, 0, 0, 5, 4).is_none(), "{name}: luma_split");
    }
    assert!(!valid_file(&dir.path().join("нет.raw")));
}

#[test]
fn file_longer_than_the_header_promises_is_still_valid() {
    // лишний хвост не мешает: читаем только то, что обещал заголовок
    let dir = TempDir::new("longer");
    let file = dir.path().join("bg-0.raw");
    let mut px = sample(5, 4);
    px.extend_from_slice(&[1, 2, 3, 4, 5]);
    write_raw(&file, 5, 4, &px).unwrap();
    assert!(valid_file(&file));
}

#[test]
fn sane_size_checks_limits_and_file_length() {
    let dir = TempDir::new("sane");
    let path = dir.path().join("f.raw");
    let f = std::fs::File::create(&path).unwrap();
    // места ровно под заголовок и картинку 32768×1
    f.set_len(HEADER + 32768 * 4).unwrap();
    assert!(sane_size(&f, 1, 1));
    assert!(sane_size(&f, 32768, 1));
    assert!(sane_size(&f, 1, 32768));
    assert!(!sane_size(&f, 32768, 2), "файл короче, чем нужно");
    assert!(!sane_size(&f, 0, 1));
    assert!(!sane_size(&f, 1, 0));
    assert!(!sane_size(&f, -1, 1));
    // даже если места хватает, больше 32768 по стороне не принимаем
    f.set_len(HEADER + 40000 * 4).unwrap();
    assert!(!sane_size(&f, 32769, 1));
    assert!(!sane_size(&f, 1, 32769));
}

#[test]
fn file_names_carry_the_monitor_number() {
    let cache = Path::new("C:\\cache");
    assert_eq!(file_for(cache, 0), cache.join("bg-0.raw"));
    assert_eq!(file_for(cache, 3), cache.join("bg-3.raw"));
    assert_eq!(prev_for(cache, 0), cache.join("bg-0.prev.raw"));
    assert_eq!(prev_for(cache, 3), cache.join("bg-3.prev.raw"));
    assert_ne!(file_for(cache, 1), prev_for(cache, 1));
}

#[test]
fn key_changes_with_file_style_color_and_monitor() {
    let dir = TempDir::new("key");
    let src = Source {
        path: None,
        style: 10,
        color: 255,
    };
    let r = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    // без картинки: пустой путь и нулевое время
    assert_eq!(key_of(&None, &src, &r), "|0|10|255|0,0,1920,1080");

    let pic = dir.path().join("pic.jpg");
    std::fs::write(&pic, b"x").unwrap();
    let secs = std::fs::metadata(&pic)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let key = key_of(&Some(pic.clone()), &src, &r);
    assert_eq!(key, format!("{}|{secs}|10|255|0,0,1920,1080", pic.display()));

    // файла нет — время 0, но путь в ключе остаётся
    let missing = dir.path().join("нет.jpg");
    assert_eq!(
        key_of(&Some(missing.clone()), &src, &r),
        format!("{}|0|10|255|0,0,1920,1080", missing.display())
    );

    // любая перемена — другой ключ
    let other_mon = RECT {
        left: 1920,
        top: 0,
        right: 3840,
        bottom: 1080,
    };
    assert_ne!(key_of(&Some(pic.clone()), &src, &other_mon), key);
    assert_ne!(
        key_of(
            &Some(pic.clone()),
            &Source {
                path: None,
                style: 2,
                color: 255
            },
            &r
        ),
        key
    );
    assert_ne!(
        key_of(
            &Some(pic),
            &Source {
                path: None,
                style: 10,
                color: 0
            },
            &r
        ),
        key
    );
}

#[test]
fn wallpaper_style_from_registry_strings() {
    let no_tile = || -> Option<String> { panic!("TileWallpaper спрашивают только при стиле 0") };
    assert_eq!(wallpaper_style(Some("10"), no_tile), 10);
    assert_eq!(wallpaper_style(Some(" 2 "), no_tile), 2);
    assert_eq!(wallpaper_style(Some("22"), no_tile), 22);
    // нет записи или в ней не число — «заполнить»
    assert_eq!(wallpaper_style(None, no_tile), 10);
    assert_eq!(wallpaper_style(Some("abc"), no_tile), 10);
    assert_eq!(wallpaper_style(Some(""), no_tile), 10);
    assert_eq!(wallpaper_style(Some("-1"), no_tile), 10);
    // стиль 0 — «по центру», а вместе с TileWallpaper = 1 — «плитка»
    assert_eq!(wallpaper_style(Some("0"), || Some("1".into())), 1);
    assert_eq!(wallpaper_style(Some("0"), || Some(" 1 ".into())), 1);
    assert_eq!(wallpaper_style(Some("0"), || Some("0".into())), 0);
    assert_eq!(wallpaper_style(Some("0"), || None), 0);
}

#[test]
fn background_color_from_registry_string() {
    assert_eq!(parse_color("0 0 0"), 0);
    assert_eq!(parse_color("255 128 0"), 0x0080FF); // красный в младшем байте
    assert_eq!(parse_color("  10   20\t30 "), 10 | (20 << 8) | (30 << 16));
    assert_eq!(parse_color("255 255 255"), 0xFFFFFF);
    // не три числа от 0 до 255 — чёрный
    for bad in ["", "10 20", "1 2 3 4", "300 0 0", "-1 0 0", "a b c", "10,20,30"] {
        assert_eq!(parse_color(bad), 0, "строка «{bad}»");
    }
}

#[test]
fn place_rects_follow_windows_wallpaper_styles() {
    let none = (0, 0, 0, 0);
    // растянуть: ровно холст
    assert_eq!(place_rects(2, (200, 100), (30, 70), none), [(0, 0, 200, 100)]);
    // вписать: целиком внутри, по центру
    assert_eq!(place_rects(6, (200, 100), (100, 100), none), [(50, 0, 100, 100)]);
    assert_eq!(place_rects(6, (100, 200), (100, 50), none), [(0, 75, 100, 50)]);
    // по центру: размер картинки не меняется (большая — вылезает за края)
    assert_eq!(place_rects(0, (100, 100), (40, 20), none), [(30, 40, 40, 20)]);
    assert_eq!(place_rects(0, (100, 100), (300, 200), none), [(-100, -50, 300, 200)]);
    // заполнить (и любой незнакомый стиль): закрывает холст целиком, лишнее — за краями
    assert_eq!(place_rects(10, (200, 100), (100, 100), none), [(0, -50, 200, 200)]);
    assert_eq!(place_rects(99, (100, 200), (100, 100), none), [(-50, 0, 200, 200)]);
}

#[test]
fn place_rects_tile_and_span() {
    let none = (0, 0, 0, 0);
    // плитка: строками слева направо, пока не закроет холст
    let tiles = place_rects(1, (100, 50), (40, 40), none);
    assert_eq!(
        tiles,
        [
            (0, 0, 40, 40),
            (40, 0, 40, 40),
            (80, 0, 40, 40),
            (0, 40, 40, 40),
            (40, 40, 40, 40),
            (80, 40, 40, 40)
        ]
    );
    // слишком мелкая картинка дала бы миллионы плиток — её просто растягиваем
    assert_eq!(place_rects(1, (1000, 1000), (1, 1), none), [(0, 0, 1000, 1000)]);
    // «на все экраны»: стол 400×100 из двух мониторов по 200; картинка 100×100 растёт до 400×400
    assert_eq!(place_rects(22, (200, 100), (100, 100), (400, 100, 0, 0)), [(0, -150, 400, 400)]);
    assert_eq!(
        place_rects(22, (200, 100), (100, 100), (400, 100, 200, 0)),
        [(-200, -150, 400, 400)]
    );
    // пустая картинка — класть нечего (и плитка не зацикливается)
    for style in [0, 1, 2, 6, 10, 22] {
        assert!(place_rects(style, (100, 100), (0, 10), none).is_empty());
        assert!(place_rects(style, (100, 100), (10, 0), none).is_empty());
    }
}

#[test]
fn luma_counts_light_and_dark_dots() {
    let dir = TempDir::new("luma");
    let white = solid_file(&dir, 8, 8, (255, 255, 255));
    assert_eq!(luma_split(&white, 0, 0, 8, 8), Some((1.0, 0.0)));
    let black = solid_file(&dir, 8, 8, (0, 0, 0));
    assert_eq!(luma_split(&black, 0, 0, 8, 8), Some((0.0, 1.0)));
    // средний серый — ни светлый, ни тёмный
    let gray = solid_file(&dir, 8, 8, (128, 128, 128));
    assert_eq!(luma_split(&gray, 0, 0, 8, 8), Some((0.0, 0.0)));
    // границы: светлая точка — ярче 165, тёмная — темнее 90
    for (level, want) in [(166, (1.0, 0.0)), (165, (0.0, 0.0)), (90, (0.0, 0.0)), (89, (0.0, 1.0))] {
        let file = solid_file(&dir, 8, 8, (level, level, level));
        assert_eq!(luma_split(&file, 0, 0, 8, 8), Some(want), "серый {level}");
    }
    // цвета весят по-разному (красный 299, зелёный 587, синий 114 из 1000): чистый зелёный — яркость 149,
    // ни светлый, ни тёмный; чистый красный (76) и чистый синий (29) — тёмные; жёлтый (225) — светлый
    let green = solid_file(&dir, 8, 8, (0, 255, 0));
    assert_eq!(luma_split(&green, 0, 0, 8, 8), Some((0.0, 0.0)));
    let red = solid_file(&dir, 8, 8, (255, 0, 0));
    assert_eq!(luma_split(&red, 0, 0, 8, 8), Some((0.0, 1.0)));
    let blue = solid_file(&dir, 8, 8, (0, 0, 255));
    assert_eq!(luma_split(&blue, 0, 0, 8, 8), Some((0.0, 1.0)));
    let yellow = solid_file(&dir, 8, 8, (255, 255, 0));
    assert_eq!(luma_split(&yellow, 0, 0, 8, 8), Some((1.0, 0.0)));
    // пустой прямоугольник и отсутствующий файл
    assert_eq!(luma_split(&white, 0, 0, 0, 8), None);
    assert_eq!(luma_split(&white, 0, 0, 8, -1), None);
    assert_eq!(luma_split(&dir.path().join("нет.raw"), 0, 0, 8, 8), None);
}

#[test]
fn luma_split_of_a_half_white_half_black_picture() {
    let dir = TempDir::new("luma-half");
    let file = dir.path().join("half.raw");
    // левая половина белая, правая чёрная; проверяются столбцы 0 и 4 — по одному из каждой половины
    let px: Vec<u8> = (0..8 * 8)
        .flat_map(|i| if i % 8 < 4 { [255, 255, 255, 0] } else { [0, 0, 0, 0] })
        .collect();
    write_raw(&file, 8, 8, &px).unwrap();
    assert_eq!(luma_split(&file, 0, 0, 8, 8), Some((0.5, 0.5)));
    assert_eq!(luma_split(&file, 0, 0, 4, 8), Some((1.0, 0.0)));
    assert_eq!(luma_split(&file, 4, 0, 4, 8), Some((0.0, 1.0)));
}

#[test]
fn thumbnail_averages_source_dots() {
    let dir = TempDir::new("thumb");
    // одноцветная картинка остаётся одноцветной, старший байт — непрозрачный
    let solid = solid_file(&dir, 4, 4, (200, 100, 50));
    assert_eq!(thumbnail(&solid, 2, 2), Some(vec![0xFFC8_6432; 4]));
    assert_eq!(thumbnail(&solid, 8, 8), Some(vec![0xFFC8_6432; 64]));
    // 2×2 → 1×1: среднее четырёх точек по каждому цвету
    let file = dir.path().join("four.raw");
    let px = [[0, 10, 100, 0], [4, 20, 120, 0], [8, 30, 140, 0], [12, 40, 160, 0]].concat();
    write_raw(&file, 2, 2, &px).unwrap();
    assert_eq!(thumbnail(&file, 1, 1), Some(vec![0xFF00_0000 | (130 << 16) | (25 << 8) | 6]));
    // невозможные размеры
    assert_eq!(thumbnail(&file, 0, 1), None);
    assert_eq!(thumbnail(&file, 1, -1), None);
    assert_eq!(thumbnail(&file, 16385, 1), None);
    assert_eq!(thumbnail(&dir.path().join("нет.raw"), 1, 1), None);
}

#[test]
fn store_keeps_the_previous_background_and_writes_the_key() {
    let dir = TempDir::new("store");
    let cache = dir.path();
    store(cache, 2, 5, 4, &sample(5, 4), "первый").unwrap();
    assert!(valid_file(&file_for(cache, 2)));
    assert!(!prev_for(cache, 2).exists(), "откладывать пока нечего");
    assert!(key_matches(cache, 2, "первый"));
    assert!(!key_matches(cache, 2, "другой"));
    assert!(!key_matches(cache, 0, "первый"), "у другого монитора своего фона нет");

    // второй фон: прежний уходит в «прошлый», ключ меняется, временного файла не остаётся
    let px: Vec<u8> = vec![9; 2 * 2 * 4];
    store(cache, 2, 2, 2, &px, "второй").unwrap();
    let mut out = vec![0u32; 20];
    assert!(
        read_rect(&prev_for(cache, 2), 0, 0, 5, 4, &mut out),
        "прошлый фон — прежняя картинка 5×4"
    );
    assert_eq!(out[6], dot(1, 1));
    let mut out = vec![0u32; 4];
    assert!(read_rect(&file_for(cache, 2), 0, 0, 2, 2, &mut out));
    assert_eq!(out, [0x0009_0909; 4]);
    assert!(key_matches(cache, 2, "второй"));
    assert!(!key_matches(cache, 2, "первый"));
    assert!(!cache.join("bg-2.raw.part").exists());

    // ключ верный, но сам файл испортился — фон считается несобранным
    std::fs::write(file_for(cache, 2), b"WCBG").unwrap();
    assert!(!key_matches(cache, 2, "второй"));
}

/// Картинка BMP (24 бита) w×h: цвет точки (x, y) — (красный, зелёный, синий) — задаёт `color`.
fn write_bmp_with(path: &Path, w: i32, h: i32, color: impl Fn(i32, i32) -> (u8, u8, u8)) {
    let row = ((w * 3 + 3) / 4 * 4) as usize;
    let mut v: Vec<u8> = Vec::new();
    v.extend_from_slice(b"BM");
    v.extend_from_slice(&((54 + row * h as usize) as u32).to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&54u32.to_le_bytes());
    v.extend_from_slice(&40u32.to_le_bytes());
    v.extend_from_slice(&w.to_le_bytes());
    v.extend_from_slice(&h.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&24u16.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&((row * h as usize) as u32).to_le_bytes());
    v.extend_from_slice(&2835i32.to_le_bytes());
    v.extend_from_slice(&2835i32.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    // в BMP строки лежат снизу вверх
    for y in (0..h).rev() {
        let mut line = Vec::with_capacity(row);
        for x in 0..w {
            let (r, g, b) = color(x, y);
            line.extend_from_slice(&[b, g, r]);
        }
        line.resize(row, 0);
        v.extend_from_slice(&line);
    }
    std::fs::write(path, v).unwrap();
}

/// Одноцветная картинка BMP (24 бита) w×h.
fn write_bmp(path: &Path, w: i32, h: i32, rgb: (u8, u8, u8)) {
    write_bmp_with(path, w, h, |_, _| rgb);
}

/// Цвета совпадают с точностью до единицы на канал (масштабирование вправе округлить иначе).
fn close_to(a: u32, b: u32) -> bool {
    [16, 8, 0].iter().all(|sh| ((a >> sh) & 0xFF).abs_diff((b >> sh) & 0xFF) <= 1)
}

/// Собирает фон одного монитора в папке теста и возвращает его точки (ошибка — сборка не удалась).
fn built(dir: &TempDir, w: i32, h: i32, path: &Option<PathBuf>, style: u32, color: u32) -> Result<Vec<u32>, String> {
    // журнал программы на время тестов выключаем: неудачная сборка пишет в него строку, а лежит он
    // в профиле пользователя (%LOCALAPPDATA%\Hora) — тесты настоящий журнал трогать не должны
    crate::util::set_log(false);
    let src = Source { path: None, style, color };
    let job = Job {
        i: 0,
        w,
        h,
        span: (w, h, 0, 0),
        path,
        key: "ключ",
    };
    build_one(dir.path(), &src, &job)?;
    let mut out = vec![0u32; (w * h) as usize];
    assert!(read_rect(&file_for(dir.path(), 0), 0, 0, w, h, &mut out), "собранный файл читается");
    Ok(out)
}

#[test]
fn background_without_a_picture_is_the_desktop_color() {
    let dir = TempDir::new("build-color");
    // цвет Windows 0x00BBGGRR: красный 10, зелёный 20, синий 30
    let px = built(&dir, 16, 12, &None, 10, 10 | (20 << 8) | (30 << 16)).unwrap();
    assert_eq!(px.len(), 16 * 12);
    assert!(px.iter().all(|&p| p == 0x000A_141E), "весь фон — цвет рабочего стола");
    assert!(key_matches(dir.path(), 0, "ключ"), "готовый фон узнаётся по ключу");
}

#[test]
fn stretched_picture_covers_the_whole_background() {
    let dir = TempDir::new("build-stretch");
    let pic = dir.path().join("pic.bmp");
    write_bmp(&pic, 8, 8, (200, 100, 50));
    let px = built(&dir, 16, 12, &Some(pic), 2, 0x00FF_FFFF).unwrap();
    assert!(
        px.iter().all(|&p| close_to(p, 0x00C8_6432)),
        "везде цвет картинки, фон не просвечивает"
    );
}

#[test]
fn centered_picture_leaves_the_desktop_color_around() {
    let dir = TempDir::new("build-center");
    let pic = dir.path().join("pic.bmp");
    write_bmp(&pic, 8, 8, (200, 100, 50));
    // холст 16×16, картинка 8×8 по центру: занимает точки с 4-й по 11-ю
    let px = built(&dir, 16, 16, &Some(pic), 0, 10 | (20 << 8) | (30 << 16)).unwrap();
    let at = |x: usize, y: usize| px[y * 16 + x];
    for (x, y) in [(0, 0), (15, 0), (0, 15), (15, 15), (2, 8), (8, 2), (13, 8)] {
        assert_eq!(at(x, y), 0x000A_141E, "точка {x},{y} — цвет рабочего стола");
    }
    for (x, y) in [(5, 5), (8, 8), (10, 10), (5, 10)] {
        assert!(close_to(at(x, y), 0x00C8_6432), "точка {x},{y} — картинка");
    }
}

#[test]
fn unreadable_picture_is_an_error_and_leaves_no_file() {
    let dir = TempDir::new("build-missing");
    let missing = Some(dir.path().join("нет-такой.png"));
    assert_eq!(built(&dir, 16, 12, &missing, 10, 0).unwrap_err(), "не удалось открыть картинку");
    // файл не картинка
    let junk = dir.path().join("junk.png");
    std::fs::write(&junk, b"this is not a picture").unwrap();
    assert_eq!(built(&dir, 16, 12, &Some(junk), 10, 0).unwrap_err(), "не удалось открыть картинку");
    assert!(!file_for(dir.path(), 0).exists(), "недособранный фон на место не кладётся");
    assert!(!key_matches(dir.path(), 0, "ключ"));
}

#[test]
fn monitor_without_size_is_refused() {
    let dir = TempDir::new("build-empty");
    for (w, h) in [(0, 10), (10, 0), (-5, 10), (10, -5)] {
        assert_eq!(built(&dir, w, h, &None, 10, 0).unwrap_err(), "у монитора нулевой размер", "{w}×{h}");
    }
}

/// Короткая контрольная сумма байтов (FNV-1a): меняется от любой изменившейся точки.
fn fnv(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

/// Пёстрая проверочная картинка 96×64: плавные переходы, клетка и «шум» — чтобы при масштабировании
/// каждая точка результата зависела от соседей и любая перемена в способе сборки была заметна.
fn write_test_picture(path: &Path) {
    write_bmp_with(path, 96, 64, |x, y| {
        let noise = ((x * 7919 + y * 104_729 + x * y * 31) % 61) as u8;
        let cell = if (x / 8 + y / 8) % 2 == 0 { 40 } else { 0 };
        let r = (x * 255 / 95) as u8;
        let g = (y * 255 / 63) as u8;
        let b = ((x + y) * 3 % 256) as u8;
        (r.saturating_sub(noise), g.saturating_sub(cell), b / 2 + noise + cell)
    });
}

/// Собирает фон монитора w×h из проверочной картинки и возвращает контрольную сумму точек файла
/// (всех четырёх байтов каждой точки, без заголовка).
fn built_sum(dir: &TempDir, pic: &Path, (w, h): (i32, i32), style: u32) -> u64 {
    crate::util::set_log(false); // см. built: настоящий журнал тесты не трогают
    let src = Source {
        path: None,
        style,
        color: 10 | (20 << 8) | (30 << 16),
    };
    let path = Some(pic.to_path_buf());
    // «на все экраны»: рабочий стол из двух таких мониторов с запасом, наш — второй, со сдвигом
    let span = (w * 2 + 37, h + 11, w + 5, 3);
    let job = Job {
        i: 0,
        w,
        h,
        span,
        path: &path,
        key: "ключ",
    };
    build_one(dir.path(), &src, &job).unwrap();
    let file = std::fs::read(file_for(dir.path(), 0)).unwrap();
    assert_eq!(file.len(), HEADER as usize + (w * h * 4) as usize, "{w}×{h}, способ {style}");
    assert_eq!(&file[..4], MAGIC);
    assert_eq!(file[4..12], [w.to_le_bytes(), h.to_le_bytes()].concat());
    fnv(&file[HEADER as usize..])
}

// Эталон: точки собранного фона не должны меняться ни на один байт, как бы ни переделывали сборку
// (порядок работы, память, число проходов). Суммы сняты с кода до всяких правок. Если тест упал после
// правки bg.rs — правка изменила картинку на рабочем столе; вернуть прежний способ, а не суммы.
// Картинку масштабирует GDI+ из Windows: если тест упал без правок в bg.rs (новая версия Windows),
// значит изменилась сама GDI+, и тогда суммы нужно снять заново.
#[test]
fn background_pixels_match_the_reference() {
    let dir = TempDir::new("build-reference");
    let pic = dir.path().join("pic.bmp");
    write_test_picture(&pic);
    // мониторы: широкий (картинка растёт), стоячий (обрезка по бокам), маленький (картинка уменьшается)
    // и «неровный» размер; способы: 10 заполнить, 6 вписать, 2 растянуть, 0 по центру, 1 плитка, 22 на все экраны
    let mut got = Vec::new();
    for size in [(160, 90), (100, 120), (48, 27), (257, 131)] {
        for style in [10, 6, 2, 0, 1, 22] {
            got.push((size, style, built_sum(&dir, &pic, size, style)));
        }
    }
    assert_eq!(got, REFERENCE, "точки фона изменились");
    // одна и та же сборка дважды даёт одно и то же
    assert_eq!(built_sum(&dir, &pic, (160, 90), 10), REFERENCE[0].2);
}

/// Контрольные суммы фона: (размер монитора, способ раскладки, сумма). Сняты с кода до правок.
const REFERENCE: [((i32, i32), u32, u64); 24] = [
    ((160, 90), 10, 0x2ea4_7530_e0b8_aa83),
    ((160, 90), 6, 0xdb3f_1ceb_8ef8_74a0),
    ((160, 90), 2, 0x3e1d_75ea_2a0a_a708),
    ((160, 90), 0, 0xa3f4_6759_c761_b8bc),
    ((160, 90), 1, 0x63d2_0767_fcad_be37),
    ((160, 90), 22, 0x08de_fd5c_4841_d876),
    ((100, 120), 10, 0x0a38_b8ac_d566_68bc),
    ((100, 120), 6, 0x756a_1691_1ef1_d960),
    ((100, 120), 2, 0xb375_bb31_164d_7d67),
    ((100, 120), 0, 0x38b2_8888_a91a_ddec),
    ((100, 120), 1, 0x864e_b961_75c4_c8cb),
    ((100, 120), 22, 0xc514_f9c0_ec44_d852),
    ((48, 27), 10, 0x84a9_b878_4b69_9794),
    ((48, 27), 6, 0xab9a_cc51_5914_cf32),
    ((48, 27), 2, 0xd5a3_66d6_e1e7_99e4),
    ((48, 27), 0, 0x883a_98f1_f9ce_a5a8),
    ((48, 27), 1, 0x8432_0256_a5b9_8bbb),
    ((48, 27), 22, 0x33e0_44f2_350e_4ac5),
    ((257, 131), 10, 0x7097_943b_b583_45c9),
    ((257, 131), 6, 0x0ed1_763c_ddb4_70d8),
    ((257, 131), 2, 0x06c3_7fc4_1e5c_0860),
    ((257, 131), 0, 0x672e_5682_d581_f3ac),
    ((257, 131), 1, 0xad4e_b6df_4d79_f16d),
    ((257, 131), 22, 0x5463_741e_9a35_1886),
];
