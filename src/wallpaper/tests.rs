// Тесты смены обоев. Сети и рабочего стола не трогают: проверяются разбор ответов Wallhaven,
// сборка адресов, выбор картинок из папок и уборка кэша (во временных папках).
use super::*;
use std::fs;
use std::time::{Duration, SystemTime};

/// Временная папка теста: своя у каждого теста и процесса, удаляется при выходе из теста.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("hora-wallpaper-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// Создаёт файл с несколькими байтами и возвращает его путь.
    fn file(&self, name: &str) -> PathBuf {
        let p = self.0.join(name);
        fs::write(&p, b"x").unwrap();
        p
    }

    /// Файл с заданным «возрастом»: чем больше `age`, тем он старее.
    fn aged(&self, name: &str, age: u64) -> PathBuf {
        let p = self.file(name);
        let t = SystemTime::now() - Duration::from_secs(10_000) - Duration::from_secs(age * 60);
        fs::File::options().write(true).open(&p).unwrap().set_modified(t).unwrap();
        p
    }

    fn has(&self, name: &str) -> bool {
        self.0.join(name).exists()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn topic(id: &str) -> &'static Topic {
    TOPICS.iter().find(|t| t.id() == id).unwrap()
}

/// Папки программы: кэш — заданный, своя папка и избранное — несуществующие (пустые).
fn dirs_with_cache(cache: &Path) -> Dirs {
    Dirs {
        cache: cache.to_path_buf(),
        folder: cache.join("no-folder"),
        favorites: cache.join("no-favorites"),
        banned: Vec::new(),
    }
}

fn names(v: &[PathBuf]) -> Vec<String> {
    let mut n: Vec<String> = v.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    n.sort();
    n
}

// --- адрес картинки ---

#[test]
fn safe_image_url_accepts_wallhaven_pictures() {
    assert!(safe_image_url("https://w.wallhaven.cc/full/ab/wallhaven-ab12cd.jpg"));
    assert!(safe_image_url("https://w.wallhaven.cc/full/ab/wallhaven-ab12cd.png"));
    assert!(safe_image_url("https://w.wallhaven.cc/full/ab/wallhaven-ab12cd.jpeg"));
    // регистр расширения не важен
    assert!(safe_image_url("https://w.wallhaven.cc/full/ab/wallhaven-ab12cd.JPG"));
    assert!(safe_image_url("https://w.wallhaven.cc/full/ab/wallhaven-ab12cd.PnG"));
    // подпапок может и не быть; в имени разрешены «-» и «_»
    assert!(safe_image_url("https://w.wallhaven.cc/a_b-1.jpg"));
}

#[test]
fn safe_image_url_rejects_foreign_hosts_and_http() {
    // сайт, а не сервер картинок
    assert!(!safe_image_url("https://wallhaven.cc/full/ab/wallhaven-ab12cd.jpg"));
    assert!(!safe_image_url("https://evil.example/full/ab/wallhaven-ab12cd.jpg"));
    // похожие на наш адреса
    assert!(!safe_image_url("https://w.wallhaven.cc.evil.example/wallhaven-ab12cd.jpg"));
    assert!(!safe_image_url("https://w.wallhaven.cc@evil.example/wallhaven-ab12cd.jpg"));
    assert!(!safe_image_url("https://w.wallhaven.cc:8443/wallhaven-ab12cd.jpg"));
    assert!(!safe_image_url("https://W.WALLHAVEN.CC/wallhaven-ab12cd.jpg"));
    // без шифрования и без схемы
    assert!(!safe_image_url("http://w.wallhaven.cc/full/ab/wallhaven-ab12cd.jpg"));
    assert!(!safe_image_url("//w.wallhaven.cc/wallhaven-ab12cd.jpg"));
    assert!(!safe_image_url("w.wallhaven.cc/wallhaven-ab12cd.jpg"));
    assert!(!safe_image_url("file:///C:/Windows/wallhaven-ab12cd.jpg"));
    assert!(!safe_image_url(""));
}

#[test]
fn safe_image_url_rejects_names_that_could_leave_the_cache() {
    // «..» и точки в имени
    assert!(!safe_image_url("https://w.wallhaven.cc/.."));
    assert!(!safe_image_url("https://w.wallhaven.cc/full/..jpg"));
    assert!(!safe_image_url("https://w.wallhaven.cc/full/...jpg"));
    assert!(!safe_image_url("https://w.wallhaven.cc/full/a..b.jpg"));
    // обратные слэши: для Windows это тоже разделитель папок
    assert!(!safe_image_url("https://w.wallhaven.cc/full/a\\b.jpg"));
    assert!(!safe_image_url("https://w.wallhaven.cc/full/..\\..\\Startup\\evil.jpg"));
    // закодированный слэш, диск и «поток» файла
    assert!(!safe_image_url("https://w.wallhaven.cc/full/a%2Fb.jpg"));
    assert!(!safe_image_url("https://w.wallhaven.cc/full/C:evil.jpg"));
    assert!(!safe_image_url("https://w.wallhaven.cc/full/a.jpg:stream"));
    // пробелы и не-латиница
    assert!(!safe_image_url("https://w.wallhaven.cc/full/a b.jpg"));
    assert!(!safe_image_url("https://w.wallhaven.cc/full/a.jpg "));
    assert!(!safe_image_url("https://w.wallhaven.cc/full/картинка.jpg"));
}

#[test]
fn safe_image_url_takes_only_last_part_as_file_name() {
    // «..» в середине пути в имя файла не попадает: в кэш ляжет просто a.jpg
    let url = "https://w.wallhaven.cc/full/../../a.jpg";
    assert!(safe_image_url(url));
    assert_eq!(file_name_of(url), "a.jpg");
    assert_eq!(
        file_name_of("https://w.wallhaven.cc/full/ab/wallhaven-ab12cd.png"),
        "wallhaven-ab12cd.png"
    );
    assert_eq!(file_name_of("no-slashes.jpg"), "no-slashes.jpg");
    assert_eq!(file_name_of("https://w.wallhaven.cc/full/"), "");
}

#[test]
fn safe_image_url_limits_name_length() {
    let ok = format!("https://w.wallhaven.cc/full/{}.jpg", "a".repeat(64));
    let long = format!("https://w.wallhaven.cc/full/{}.jpg", "a".repeat(65));
    assert!(safe_image_url(&ok));
    assert!(!safe_image_url(&long));
}

#[test]
fn safe_image_url_rejects_odd_extensions_and_empty_names() {
    for bad in [
        "https://w.wallhaven.cc/full/x.gif",
        "https://w.wallhaven.cc/full/x.webp",
        "https://w.wallhaven.cc/full/x.bmp",
        "https://w.wallhaven.cc/full/x.exe",
        "https://w.wallhaven.cc/full/x.jpg.exe",
        "https://w.wallhaven.cc/full/x.exe.jpg",
        "https://w.wallhaven.cc/full/x.jpg?download=1",
        "https://w.wallhaven.cc/full/x.jpg#part",
        "https://w.wallhaven.cc/full/x.",
        "https://w.wallhaven.cc/full/x",
        // пустое имя
        "https://w.wallhaven.cc/full/.jpg",
        "https://w.wallhaven.cc/full/x.jpg/",
        "https://w.wallhaven.cc/full/",
        "https://w.wallhaven.cc/",
    ] {
        assert!(!safe_image_url(bad), "должен быть отклонён: {bad}");
    }
}

// --- разбор ответа Wallhaven ---

#[test]
fn extract_paths_unescapes_slashes_and_finds_every_picture() {
    let json = concat!(
        r#"{"data":[{"id":"ab12cd","short_path":"no","path":"https:\/\/w.wallhaven.cc\/full\/ab\/wallhaven-ab12cd.jpg","#,
        r#""thumbs":{"large":"https:\/\/th.wallhaven.cc\/lg\/ab\/ab12cd.jpg"}},"#,
        r#"{"id":"zz99","path":"https:\/\/w.wallhaven.cc\/full\/zz\/wallhaven-zz99.png"}],"#,
        r#""meta":{"current_page":1,"last_page":12}}"#
    );
    assert_eq!(
        extract_paths(json),
        vec![
            "https://w.wallhaven.cc/full/ab/wallhaven-ab12cd.jpg",
            "https://w.wallhaven.cc/full/zz/wallhaven-zz99.png"
        ]
    );
    // слэши могут прийти и без экранирования
    assert_eq!(
        extract_paths(r#"{"path":"https://w.wallhaven.cc/x.jpg"}"#),
        vec!["https://w.wallhaven.cc/x.jpg"]
    );
}

#[test]
fn extract_paths_survives_truncated_json() {
    // ответ оборвался посреди второго адреса — первый всё равно получаем
    let cut = r#"{"data":[{"path":"https:\/\/w.wallhaven.cc\/full\/ab\/wallhaven-ab12cd.jpg"},{"path":"https:\/\/w.wallhaven.cc\/fu"#;
    assert_eq!(extract_paths(cut), vec!["https://w.wallhaven.cc/full/ab/wallhaven-ab12cd.jpg"]);
    assert!(extract_paths(r#"{"data":[{"path":""#).is_empty());
    assert!(extract_paths(r#"{"data":[{"path":"#).is_empty());
    assert!(extract_paths(r#"{"data":[],"meta":{"last_page":1}}"#).is_empty());
    assert!(extract_paths("").is_empty());
    // пустое значение — пустая строка (её потом отсеет safe_image_url)
    assert_eq!(extract_paths(r#"{"path":""}"#), vec![""]);
    assert!(!safe_image_url(""));
}

#[test]
fn json_number_reads_plain_numbers_only() {
    let json = r#"{"meta":{"current_page":3,"last_page":12,"per_page":24,"total":0}}"#;
    assert_eq!(json_number(json, "last_page"), Some(12));
    assert_eq!(json_number(json, "current_page"), Some(3));
    assert_eq!(json_number(json, "total"), Some(0));
    assert_eq!(json_number(json, "missing"), None);
    // число в кавычках, отрицательное, слишком большое, оборванный ответ — не число
    assert_eq!(json_number(r#"{"last_page":"12"}"#, "last_page"), None);
    assert_eq!(json_number(r#"{"last_page":-1}"#, "last_page"), None);
    assert_eq!(json_number(r#"{"last_page":99999999999999999999999999}"#, "last_page"), None);
    assert_eq!(json_number(r#"{"last_page":"#, "last_page"), None);
    assert_eq!(json_number("", "last_page"), None);
    // конец строки сразу после числа
    assert_eq!(json_number(r#"{"last_page":7"#, "last_page"), Some(7));
}

// --- подбор пропорций и кодирование адреса ---

#[test]
fn ratio_for_picks_nearest_known_ratio() {
    assert_eq!(ratio_for(1920, 1080), "16x9");
    assert_eq!(ratio_for(1366, 768), "16x9");
    assert_eq!(ratio_for(2560, 1600), "16x10");
    assert_eq!(ratio_for(1920, 1200), "16x10");
    assert_eq!(ratio_for(3440, 1440), "21x9");
    assert_eq!(ratio_for(2560, 1080), "21x9");
    assert_eq!(ratio_for(5120, 1440), "32x9");
    assert_eq!(ratio_for(1024, 768), "4x3");
    assert_eq!(ratio_for(1280, 1024), "4x3");
    assert_eq!(ratio_for(3000, 2000), "3x2");
}

#[test]
fn ratio_for_falls_back_on_bad_sizes() {
    assert_eq!(ratio_for(0, 1080), "16x9");
    assert_eq!(ratio_for(1920, 0), "16x9");
    assert_eq!(ratio_for(0, 0), "16x9");
    assert_eq!(ratio_for(-1920, 1080), "16x9");
    assert_eq!(ratio_for(1024, -768), "16x9");
    assert_eq!(ratio_for(i32::MIN, i32::MIN), "16x9");
}

#[test]
fn url_encode_escapes_everything_but_safe_characters() {
    assert_eq!(url_encode("nature"), "nature");
    assert_eq!(url_encode("AZaz09-_.~"), "AZaz09-_.~");
    assert_eq!(url_encode("fantasy art"), "fantasy%20art");
    assert_eq!(url_encode("+nature -\"video games\""), "%2Bnature%20-%22video%20games%22");
    assert_eq!(url_encode("a/b?c=d&e,f"), "a%2Fb%3Fc%3Dd%26e%2Cf");
    assert_eq!(url_encode("a\tb"), "a%09b");
    // не-латиница кодируется побайтно (UTF-8)
    assert_eq!(url_encode("я"), "%D1%8F");
    // пробелы по краям отбрасываются
    assert_eq!(url_encode("  sea  "), "sea");
    assert_eq!(url_encode(""), "");
    assert_eq!(url_encode("   "), "");
}

// --- категории ---

#[test]
fn topic_query_requires_tag_and_excludes_art_for_photo_topics() {
    assert_eq!(
        topic_query(topic("nature")),
        r#"+nature -"video games" -"video game art" -"pixel art" -"digital art""#
    );
    // в запрос идёт слово для Wallhaven, а не наш id
    assert_eq!(
        topic_query(topic("cars")),
        r#"+car -"video games" -"video game art" -"pixel art" -"digital art""#
    );
    assert!(topic_query(topic("japan")).starts_with("+Japan -"));
}

#[test]
fn topic_query_keeps_plain_query_for_other_topics() {
    assert_eq!(topic_query(topic("space")), "space");
    assert_eq!(topic_query(topic("fantasy")), "fantasy art");
    assert_eq!(topic_query(topic("games")), "video games");
    // у аниме запроса нет: его задаёт раздел сайта
    assert_eq!(topic_query(topic("anime")), "");
    assert_eq!(topic("anime").categories(), "010");
}

#[test]
fn topics_table_is_consistent() {
    // id не повторяются — иначе выбор в меню и в config.ini стал бы двусмысленным
    let mut ids: Vec<&str> = TOPICS.iter().map(|t| t.id()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), TOPICS.len());
    // под номера пунктов меню отведено 40 мест
    assert!(TOPICS.len() <= 40);
    // каждая «фото»-категория есть в общем списке и ищет по непустому слову
    for id in PHOTO_TOPICS {
        let t = TOPICS.iter().find(|t| t.id() == id).unwrap_or_else(|| panic!("нет категории {id}"));
        assert!(!t.query().is_empty(), "у фото-категории {id} пустой запрос");
    }
    // разделы сайта — три цифры 0/1
    for t in &TOPICS {
        let cats = t.categories();
        assert!(
            cats.len() == 3 && cats.chars().all(|c| c == '0' || c == '1'),
            "разделы у {}: {cats}",
            t.id()
        );
        assert!(!t.title().is_empty(), "у категории {} нет названия", t.id());
    }
}

// Таблица категорий записана без имён полей, по порядку — порядок обязан совпадать с именами.
#[test]
fn topic_names_match_field_order() {
    let t = Topic::new("id", "Название", "запрос", "101");
    assert_eq!((t.id(), t.title(), t.query(), t.categories()), ("id", "Название", "запрос", "101"));
}

#[test]
fn selected_topics_parses_config_string() {
    let ids = |s: &str| -> Vec<&'static str> { selected_topics(s).iter().map(|t| t.id()).collect() };
    assert_eq!(ids("nature"), vec!["nature"]);
    // пробелы и пустые куски не мешают, неизвестные id пропускаются
    assert_eq!(ids(" nature , space ,, unknown,"), vec!["nature", "space"]);
    // порядок — как в общем списке, а не как в настройках; повторы не удваивают
    assert_eq!(ids("space,nature,space"), vec!["nature", "space"]);
    // регистр важен: id пишутся строчными
    assert!(ids("Nature").is_empty());
    assert!(ids("").is_empty());
    assert!(ids(" , ,").is_empty());
}

#[test]
fn key_of_is_lowercase_name_without_extension() {
    assert_eq!(key_of(Path::new(r"C:\Walls\Wallhaven-AbC12.JPG")), "wallhaven-abc12");
    assert_eq!(key_of(Path::new("wallhaven-abc12.png")), "wallhaven-abc12");
    // отбрасывается только последнее расширение
    assert_eq!(key_of(Path::new("a.b.png")), "a.b");
    assert_eq!(key_of(Path::new("NoExt")), "noext");
    assert_eq!(key_of(Path::new("Закат.jpg")), "закат");
    assert_eq!(key_of(Path::new("")), "");
    assert_eq!(key_of(Path::new("..")), "");
}

#[test]
fn fit_code_maps_names_to_windows_positions() {
    assert_eq!(fit_code(WallFit::Center), 0);
    assert_eq!(fit_code(WallFit::Tile), 1);
    assert_eq!(fit_code(WallFit::Stretch), 2);
    assert_eq!(fit_code(WallFit::Fit), 3);
    assert_eq!(fit_code(WallFit::Fill), 4);
    assert_eq!(fit_code(WallFit::Span), 5);
    // непонятное слово в файле настроек — «заполнить»
    assert_eq!(fit_code(WallFit::default()), 4);
}

// --- чёрный список ---

#[test]
fn blacklist_round_trip() {
    let d = TempDir::new("bl-round");
    let path = d.path().join("blacklist.txt");
    let list = vec!["wallhaven-ab12cd".to_string(), "моя картинка".to_string()];
    save_blacklist(&path, &list).unwrap();
    assert_eq!(load_blacklist(&path).unwrap(), list);
    // временный файл за собой не оставляем: в папке только сам список
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
    // повторное сохранение заменяет список целиком
    save_blacklist(&path, &["other".to_string()]).unwrap();
    assert_eq!(load_blacklist(&path).unwrap(), vec!["other"]);
    // пустой список — в файле остаётся только пояснение
    save_blacklist(&path, &[]).unwrap();
    assert!(load_blacklist(&path).unwrap().is_empty());
    assert!(fs::read_to_string(&path).unwrap().starts_with("; "));
}

#[test]
fn blacklist_skips_comments_and_blank_lines() {
    let d = TempDir::new("bl-comments");
    let path = d.path().join("blacklist.txt");
    fs::write(
        &path,
        "; пояснение\r\n# ещё одно\r\n\r\n   \r\n  Wallhaven-AB12  \r\nsecond\nthird ; не комментарий\n",
    )
    .unwrap();
    // имена приводятся к строчным, пробелы по краям убираются; «;» в середине строки — часть имени
    assert_eq!(
        load_blacklist(&path).unwrap(),
        vec!["wallhaven-ab12", "second", "third ; не комментарий"]
    );
}

#[test]
fn blacklist_reads_utf16_and_utf8_with_bom() {
    let d = TempDir::new("bl-utf16");
    let text = "; комментарий\r\nWallhaven-AB12\r\nвторая\r\n";
    // так сохраняет Блокнот в режиме «Юникод»: метка FF FE и по два байта на знак
    let mut bytes = vec![0xFF, 0xFE];
    for u in text.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    let path = d.path().join("utf16.txt");
    fs::write(&path, &bytes).unwrap();
    assert_eq!(load_blacklist(&path).unwrap(), vec!["wallhaven-ab12", "вторая"]);
    // оборванный файл (лишний байт в конце) читается так же
    bytes.push(0x41);
    fs::write(&path, &bytes).unwrap();
    assert_eq!(load_blacklist(&path).unwrap(), vec!["wallhaven-ab12", "вторая"]);
    // UTF-8 с меткой: метка не должна прилипнуть к первому имени и не должна прятать комментарий
    let path8 = d.path().join("utf8.txt");
    fs::write(&path8, b"\xEF\xBB\xBFfirst\nsecond\n").unwrap();
    assert_eq!(load_blacklist(&path8).unwrap(), vec!["first", "second"]);
    fs::write(&path8, b"\xEF\xBB\xBF; comment\nsecond\n").unwrap();
    assert_eq!(load_blacklist(&path8).unwrap(), vec!["second"]);
}

#[test]
fn blacklist_missing_file_is_empty_but_unreadable_is_error() {
    let d = TempDir::new("bl-missing");
    assert!(load_blacklist(&d.path().join("nope.txt")).unwrap().is_empty());
    // «файл есть, но не читается» (здесь это папка) — ошибка: такой список нельзя перезаписывать
    assert!(load_blacklist(d.path()).is_err());
}

#[test]
fn blacklist_save_strips_control_characters() {
    let d = TempDir::new("bl-control");
    let path = d.path().join("blacklist.txt");
    // перевод строки в имени не должен превратиться в две записи, пустые имена не пишутся
    let list = vec!["a\nb".to_string(), "\t\r\n".to_string(), String::new(), "ok\u{7}".to_string()];
    save_blacklist(&path, &list).unwrap();
    assert_eq!(load_blacklist(&path).unwrap(), vec!["ab", "ok"]);
    let raw = fs::read_to_string(&path).unwrap();
    assert!(raw.ends_with("ab\r\nok\r\n"), "неожиданный хвост файла: {raw:?}");
}

// --- картинки в папках ---

#[test]
fn list_keys_and_find_by_key_see_only_image_files() {
    let d = TempDir::new("keys");
    d.file("Sunset.JPG");
    d.file("sunset.png");
    d.file("b.bmp");
    d.file("notes.txt");
    d.file("noext");
    // папка с «картинным» именем — не картинка
    fs::create_dir(d.path().join("dir.jpg")).unwrap();
    let mut keys = list_keys(d.path());
    keys.sort();
    assert_eq!(keys, vec!["b", "sunset", "sunset"]);
    assert_eq!(names(&find_by_key(d.path(), "sunset")), vec!["Sunset.JPG", "sunset.png"]);
    assert_eq!(names(&find_by_key(d.path(), "b")), vec!["b.bmp"]);
    assert!(find_by_key(d.path(), "notes").is_empty());
    // несуществующая папка — просто пусто
    assert!(list_keys(&d.path().join("nope")).is_empty());
}

#[test]
fn pick_local_empty_or_missing_folder_gives_nothing() {
    let d = TempDir::new("local-empty");
    let mut rng = Rng::new();
    assert_eq!(pick_local(d.path(), &[], &[], true, &mut rng), None);
    assert_eq!(pick_local(&d.path().join("nope"), &[], &[], true, &mut rng), None);
    // не-картинки не в счёт
    d.file("readme.txt");
    assert_eq!(pick_local(d.path(), &[], &[], true, &mut rng), None);
}

#[test]
fn pick_local_avoids_excluded_and_banned() {
    let d = TempDir::new("local-exclude");
    let a = d.file("a.jpg");
    let b = d.file("B.png");
    let c = d.file("c.jpg");
    let mut rng = Rng::new();
    // выбор случайный — повторяем много раз, результат должен быть один и тот же
    for _ in 0..40 {
        // a стоит сейчас, c в чёрном списке — остаётся только b
        assert_eq!(
            pick_local(d.path(), std::slice::from_ref(&a), &["c".to_string()], true, &mut rng),
            Some(b.clone())
        );
        // исключение работает по имени, а не по пути: та же картинка из другой папки тоже «уже стоит»
        let elsewhere = [PathBuf::from(r"C:\other\A.JPEG"), PathBuf::from(r"D:\x\b.bmp")];
        assert_eq!(pick_local(d.path(), &elsewhere, &[], true, &mut rng), Some(c.clone()));
    }
    // без ограничений попадается любая из трёх
    let got = pick_local(d.path(), &[], &[], true, &mut rng).unwrap();
    assert!([&a, &b, &c].contains(&&got));
    // всё в чёрном списке — ничего, даже с repeat
    let all = ["a".to_string(), "b".to_string(), "c".to_string()];
    assert_eq!(pick_local(d.path(), &[], &all, true, &mut rng), None);
}

#[test]
fn pick_local_repeat_decides_whether_current_can_return() {
    let d = TempDir::new("local-repeat");
    let only = d.file("only.jpg");
    let mut rng = Rng::new();
    // картинка одна и она уже стоит: с repeat берём её же, без repeat — ничего
    assert_eq!(
        pick_local(d.path(), std::slice::from_ref(&only), &[], true, &mut rng),
        Some(only.clone())
    );
    assert_eq!(pick_local(d.path(), std::slice::from_ref(&only), &[], false, &mut rng), None);
    // чёрный список сильнее repeat
    assert_eq!(
        pick_local(d.path(), std::slice::from_ref(&only), &["only".to_string()], true, &mut rng),
        None
    );
    // если есть другая — берём её при любом repeat
    let other = d.file("other.jpg");
    for repeat in [true, false] {
        for _ in 0..20 {
            assert_eq!(
                pick_local(d.path(), std::slice::from_ref(&only), &[], repeat, &mut rng),
                Some(other.clone())
            );
        }
    }
}

// --- кэш и его категории ---

#[test]
fn topics_file_round_trip() {
    let d = TempDir::new("topics-file");
    assert!(read_topics(d.path()).is_empty());
    remember_topic(d.path(), "Wallhaven-AB12.JPG", "nature");
    remember_topic(d.path(), "wallhaven-zz99.png", "");
    // имена хранятся строчными; пустая категория — картинка по своему запросу
    assert_eq!(
        read_topics(d.path()),
        vec![tag("wallhaven-ab12.jpg", "nature"), tag("wallhaven-zz99.png", "")]
    );
    // строки без табуляции пропускаются, имя при чтении приводится к строчным
    fs::write(topics_file(d.path()), "мусор без табуляции\nNAME.JPG\tspace\n\n").unwrap();
    assert_eq!(read_topics(d.path()), vec![tag("name.jpg", "space")]);
}

fn tag(file: &str, topic: &str) -> TopicTag {
    TopicTag {
        file: file.into(),
        topic: topic.into(),
    }
}

// Сбой питания оборвал прошлую запись на полуслове: файл кончается обрубком без перевода строки.
// Раньше новая запись приклеивалась к обрубку и пропадала вместе с ним.
#[test]
fn remember_topic_survives_torn_last_line() {
    let d = TempDir::new("topics-torn");
    fs::write(topics_file(d.path()), "a.jpg\tnature\nwallhaven-обру").unwrap();
    remember_topic(d.path(), "b.jpg", "space");
    remember_topic(d.path(), "c.jpg", "sea");
    assert_eq!(
        read_topics(d.path()),
        vec![tag("a.jpg", "nature"), tag("b.jpg", "space"), tag("c.jpg", "sea")]
    );
    // целый файл лишних пустых строк не получает
    let clean = TempDir::new("topics-clean");
    remember_topic(clean.path(), "a.jpg", "nature");
    remember_topic(clean.path(), "b.jpg", "space");
    assert_eq!(
        fs::read_to_string(topics_file(clean.path())).unwrap(),
        "a.jpg\tnature\nb.jpg\tspace\n"
    );
}

#[test]
fn pick_cache_uses_only_selected_topics() {
    let d = TempDir::new("cache-topics");
    let n1 = d.file("n1.jpg");
    let n2 = d.file("N2.JPG");
    let s1 = d.file("s1.jpg");
    let unknown = d.file("unknown.jpg");
    fs::write(
        topics_file(d.path()),
        "n1.jpg\tnature\nn2.jpg\tnature\ns1.jpg\tspace\nghost.jpg\tnature\n",
    )
    .unwrap();
    let dirs = dirs_with_cache(d.path());
    let mut rng = Rng::new();
    let cfg = |topics: &str| Config {
        topics: topics.into(),
        ..Config::default()
    };

    for _ in 0..40 {
        // «Космос»: только s1 (его не вытеснит ни «Природа», ни картинка без записи)
        assert_eq!(pick_cache(&cfg("space"), &dirs, &[], &mut rng), Some(s1.clone()));
        // «Природа», n1 уже стоит — остаётся n2 (регистр имени файла не мешает)
        assert_eq!(
            pick_cache(&cfg("nature"), &dirs, std::slice::from_ref(&n1), &mut rng),
            Some(n2.clone())
        );
        // обе «природные» уже стоят — повтор допустим, но только из своей категории
        let got = pick_cache(&cfg("nature"), &dirs, &[n1.clone(), n2.clone()], &mut rng).unwrap();
        assert!(got == n1 || got == n2);
        // две категории — картинка без записи всё равно не попадается
        let got = pick_cache(&cfg("nature,space"), &dirs, &[], &mut rng).unwrap();
        assert!(got != unknown);
    }
    // в выбранной категории в кэше ничего нет
    assert_eq!(pick_cache(&cfg("cats"), &dirs, &[], &mut rng), None);
    // чёрный список
    let banned = Dirs {
        banned: vec!["s1".to_string()],
        ..dirs_with_cache(d.path())
    };
    assert_eq!(pick_cache(&cfg("space"), &banned, &[], &mut rng), None);
}

#[test]
fn pick_cache_without_topics_takes_any_picture() {
    let d = TempDir::new("cache-any");
    let a = d.file("a.jpg");
    let b = d.file("b.jpg");
    fs::write(topics_file(d.path()), "a.jpg\tnature\n").unwrap();
    let dirs = dirs_with_cache(d.path());
    let cfg = Config {
        topics: String::new(),
        ..Config::default()
    };
    let mut rng = Rng::new();
    // категории не выбраны — запись в topics.txt не нужна: b без записи тоже годится
    for _ in 0..20 {
        assert_eq!(pick_cache(&cfg, &dirs, std::slice::from_ref(&a), &mut rng), Some(b.clone()));
    }
    // пустой кэш
    let empty = TempDir::new("cache-any-empty");
    assert_eq!(pick_cache(&cfg, &dirs_with_cache(empty.path()), &[], &mut rng), None);
}

#[test]
fn prune_cache_keeps_newest_and_current() {
    let d = TempDir::new("prune");
    let old_current = d.aged("old-current.jpg", 50);
    d.aged("old.jpg", 40);
    d.aged("mid.png", 30);
    d.aged("new.jpg", 20);
    d.aged("newest.jpeg", 10);
    // чужие и посторонние файлы: фон под часами (в том числе с «картинным» расширением), заметки
    d.aged("bg-0.jpg", 90);
    d.aged("bg-1.bin", 90);
    d.aged("notes.txt", 90);
    // недокачанный файл
    d.aged("half.part", 5);
    let tags = "old-current.jpg\tnature\nold.jpg\tspace\nmid.png\tsea\nnew.jpg\tcity\nnewest.jpeg\tdark\nghost.jpg\tnature\n";
    fs::write(topics_file(d.path()), tags).unwrap();

    prune_cache(d.path(), 3, &[old_current]);

    // остались три самых свежих и текущая (хотя она самая старая); удалена только old.jpg
    for name in ["newest.jpeg", "new.jpg", "mid.png", "old-current.jpg"] {
        assert!(d.has(name), "должен остаться {name}");
    }
    assert!(!d.has("old.jpg"));
    assert!(!d.has("half.part"));
    for name in ["bg-0.jpg", "bg-1.bin", "notes.txt"] {
        assert!(d.has(name), "не наш файл {name} трогать нельзя");
    }
    // в topics.txt — только записи о файлах, что остались, в прежнем порядке
    assert_eq!(
        fs::read_to_string(topics_file(d.path())).unwrap(),
        "old-current.jpg\tnature\nmid.png\tsea\nnew.jpg\tcity\nnewest.jpeg\tdark\n"
    );
}

#[test]
fn prune_cache_never_keeps_fewer_than_two() {
    let d = TempDir::new("prune-min");
    d.aged("a.jpg", 30);
    d.aged("b.jpg", 20);
    d.aged("c.jpg", 10);
    // keep = 0 в настройках не должен опустошить кэш: остаются две самые свежие
    prune_cache(d.path(), 0, &[]);
    assert!(!d.has("a.jpg"));
    assert!(d.has("b.jpg") && d.has("c.jpg"));
    // записей о категориях не было — файл topics.txt не появляется
    assert!(!topics_file(d.path()).exists());
}

#[test]
fn prune_cache_below_limit_only_removes_part_files() {
    let d = TempDir::new("prune-small");
    d.aged("a.jpg", 30);
    d.aged("b.jpg", 20);
    d.aged("broken.part", 1);
    let tags = "a.jpg\tnature\nghost.jpg\tspace\n";
    fs::write(topics_file(d.path()), tags).unwrap();
    prune_cache(d.path(), 30, &[]);
    assert!(d.has("a.jpg") && d.has("b.jpg"));
    assert!(!d.has("broken.part"));
    // удалять было нечего — список категорий не переписывается
    assert_eq!(fs::read_to_string(topics_file(d.path())).unwrap(), tags);
    // несуществующая папка — не ошибка
    prune_cache(&d.path().join("nope"), 3, &[]);
}

// --- адрес поиска Wallhaven ---

#[test]
fn search_base_builds_address() {
    assert_eq!(
        search_base("100", "1920x1080", "16x9", ""),
        "https://wallhaven.cc/api/v1/search?categories=100&purity=100&atleast=1920x1080&ratios=16x9"
    );
    // запятая между пропорциями остаётся запятой
    assert_eq!(
        search_base("010", "3440x1440", "21x9,32x9,48x9", ""),
        "https://wallhaven.cc/api/v1/search?categories=010&purity=100&atleast=3440x1440&ratios=21x9,32x9,48x9"
    );
    // пустые пропорции и пустой запрос в адрес не попадают
    assert_eq!(
        search_base("111", "1280x720", "", ""),
        "https://wallhaven.cc/api/v1/search?categories=111&purity=100&atleast=1280x720"
    );
    // запрос кодируется целиком: плюс, кавычки, пробелы
    assert_eq!(
        search_base("100", "1920x1080", "16x9", &topic_query(topic("sea"))),
        concat!(
            "https://wallhaven.cc/api/v1/search?categories=100&purity=100&atleast=1920x1080&ratios=16x9",
            "&q=%2Bsea%20-%22video%20games%22%20-%22video%20game%20art%22%20-%22pixel%20art%22%20-%22digital%20art%22"
        )
    );
    // значения из config.ini не могут дописать свои параметры в адрес
    let base = search_base("100&purity=111", "1x1&x=y", "16x9&z=1", "a&b=c");
    assert_eq!(base.matches('&').count(), 4);
    assert!(base.contains("categories=100%26purity%3D111&purity=100&"));
    // только безопасные картинки — всегда
    assert!(base.contains("&purity=100&"));
}

#[test]
fn page_urls_add_sorting() {
    let base = search_base("100", "1920x1080", "16x9", "space");
    assert_eq!(random_url(&base, "ab12cd"), format!("{base}&sorting=random&seed=ab12cd"));
    assert_eq!(toplist_url(&base, "1y", 3), format!("{base}&sorting=toplist&topRange=1y&page=3"));
    // срок из config.ini тоже кодируется
    assert_eq!(toplist_url("B", "1M&x=1", 1), "B&sorting=toplist&topRange=1M%26x%3D1&page=1");
}

#[test]
fn search_variants_for_single_screen() {
    let auto = Config::default();
    assert_eq!(search_variants(&auto, (1920, 1080), false), vec![variant("1920x1080", "16x9")]);
    assert_eq!(search_variants(&auto, (2560, 1600), false), vec![variant("2560x1600", "16x10")]);
    // маленький экран: меньше 1280x720 не просим; пропорции — по настоящему размеру
    assert_eq!(search_variants(&auto, (800, 600), false), vec![variant("1280x720", "4x3")]);
    // пустое значение и AUTO в любом регистре — тоже «как у монитора»
    let empty = Config {
        atleast: String::new(),
        ratios: "Auto".into(),
        ..Config::default()
    };
    assert_eq!(search_variants(&empty, (1920, 1080), false), vec![variant("1920x1080", "16x9")]);
    // свои значения из настроек идут как есть (пустые пропорции — «любые»)
    let own = Config {
        atleast: "2560x1440".into(),
        ratios: "16x9,16x10".into(),
        ..Config::default()
    };
    assert_eq!(search_variants(&own, (1920, 1080), false), vec![variant("2560x1440", "16x9,16x10")]);
    let any = Config {
        ratios: String::new(),
        ..Config::default()
    };
    assert_eq!(search_variants(&any, (1920, 1080), false), vec![variant("1920x1080", "")]);
}

fn variant(atleast: &str, ratios: &str) -> Variant {
    Variant {
        atleast: atleast.into(),
        ratios: ratios.into(),
    }
}

// Монитор повёрнут вертикально. Раньше для него выходило «4x3» (картинка «лёжа») и минимум
// 1280 по ширине — на экране шириной 1080 такие условия отсекали почти все подходящие картинки.
#[test]
fn portrait_screen_gets_portrait_pictures() {
    assert_eq!(ratio_for(1080, 1920), "9x16");
    assert_eq!(ratio_for(1440, 2560), "9x16");
    assert_eq!(ratio_for(1200, 1920), "10x16");
    assert_eq!(ratio_for(1600, 2560), "10x16");
    assert_eq!(ratio_for(1080, 2160), "9x18");
    // старые вертикальные экраны 3:4 и 4:5 — ближайшее из вертикальных
    assert_eq!(ratio_for(768, 1024), "10x16");
    assert_eq!(ratio_for(1024, 1280), "10x16");
    // квадратный экран вертикальным не считается
    assert_eq!(ratio_for(1920, 1920), "4x3");
    let auto = Config::default();
    assert_eq!(search_variants(&auto, (1080, 1920), false), vec![variant("1080x1920", "9x16")]);
    assert_eq!(search_variants(&auto, (1200, 1920), false), vec![variant("1200x1920", "10x16")]);
    // маленький вертикальный экран: минимум 720x1280 — длинной стороной вверх
    assert_eq!(auto_atleast((600, 800)), "720x1280");
    assert_eq!(auto_atleast((1080, 1920)), "1080x1920");
    // для горизонтального минимум прежний
    assert_eq!(auto_atleast((800, 600)), "1280x720");
    assert_eq!(auto_atleast((3840, 2160)), "3840x2160");
}

#[test]
fn search_variants_for_span_try_ultrawide_first() {
    // настройки размера и пропорций для единых обоев не действуют
    let cfg = Config {
        atleast: "640x480".into(),
        ratios: "4x3".into(),
        ..Config::default()
    };
    assert_eq!(
        search_variants(&cfg, (5760, 1080), true),
        vec![variant("3440x1080", "21x9,32x9,48x9"), variant("3840x1080", "16x9,16x10")]
    );
    // ширина ограничена сверху, высота — с обеих сторон
    assert_eq!(search_variants(&cfg, (7680, 4320), true)[0].atleast, "3440x2160");
    assert_eq!(search_variants(&cfg, (7680, 4320), true)[1].atleast, "3840x2160");
    assert_eq!(search_variants(&cfg, (3000, 600), true)[0].atleast, "3000x720");
    assert_eq!(search_variants(&cfg, (3000, 600), true)[1].atleast, "3000x720");
}

#[test]
fn search_terms_for_own_query_and_for_topic() {
    let cfg = Config {
        query: "  cozy room  ".into(),
        categories: "110".into(),
        top_range: "1M".into(),
        ..Config::default()
    };
    // без категории — свой запрос из настроек, срок как задан
    assert_eq!(
        search_terms(&cfg, None),
        Search {
            query: "cozy room".into(),
            categories: "110".into(),
            top_range: "1M".into(),
            topic: ""
        }
    );
    // категория: её запрос и разделы; «за месяц» заменяется на «за год»
    assert_eq!(
        search_terms(&cfg, Some(topic("space"))),
        Search {
            query: "space".into(),
            categories: "100".into(),
            top_range: "1y".into(),
            topic: "space"
        }
    );
    assert_eq!(search_terms(&cfg, Some(topic("anime"))).categories, "010");
    assert_eq!(search_terms(&cfg, Some(topic("nature"))).query, topic_query(topic("nature")));
    // другой срок остаётся как есть
    let week = Config {
        top_range: "1w".into(),
        ..Config::default()
    };
    assert_eq!(search_terms(&week, Some(topic("space"))).top_range, "1w");
}

#[test]
fn is_fresh_checks_cache_and_blacklist() {
    let d = TempDir::new("fresh");
    d.file("wallhaven-seen.jpg");
    let banned = vec!["wallhaven-banned".to_string()];
    assert!(is_fresh("https://w.wallhaven.cc/full/ne/wallhaven-new.jpg", d.path(), &banned));
    // уже лежит в кэше
    assert!(!is_fresh("https://w.wallhaven.cc/full/se/wallhaven-seen.jpg", d.path(), &banned));
    // в чёрном списке — при любом расширении и регистре
    assert!(!is_fresh("https://w.wallhaven.cc/full/ba/wallhaven-banned.png", d.path(), &banned));
    assert!(!is_fresh("https://w.wallhaven.cc/full/ba/Wallhaven-BANNED.jpg", d.path(), &banned));
    // адрес без имени файла
    assert!(!is_fresh("https://w.wallhaven.cc/full/", d.path(), &banned));
}

// --- вид ошибки и перебор категорий ---

#[test]
fn fetch_error_messages_match_translations() {
    assert_eq!(
        FetchError::AllSeen.into_message(),
        tr("на Wallhaven не нашлось новых картинок (все уже были)")
    );
    assert_eq!(
        FetchError::NotFound.into_message(),
        tr("Wallhaven ничего не нашёл по этим настройкам")
    );
    assert_ne!(FetchError::AllSeen.into_message(), FetchError::NotFound.into_message());
    // чужой текст (сеть, диск) передаётся как есть
    assert_eq!(
        FetchError::Other("нет ответа от wallhaven.cc (код 12007)".into()).into_message(),
        "нет ответа от wallhaven.cc (код 12007)"
    );
    assert_eq!(FetchError::from("x".to_string()), FetchError::Other("x".into()));
    assert!(FetchError::AllSeen.is_nothing());
    assert!(FetchError::NotFound.is_nothing());
    assert!(!FetchError::Other(String::new()).is_nothing());
}

#[test]
fn fetch_error_kind_does_not_depend_on_text() {
    // Раньше «пусто» узнавали по тексту ошибки. Сетевая ошибка с точно таким же текстом
    // не должна считаться «пусто» — иначе при обрыве сети перебирались бы все категории.
    let same_text = FetchError::Other(FetchError::NotFound.into_message());
    assert!(!same_text.is_nothing());
    let mut calls = 0;
    let r = try_topics(["a", "b", "c"], |_| {
        calls += 1;
        Err(FetchError::Other(FetchError::AllSeen.into_message()))
    });
    assert_eq!(calls, 1);
    assert_eq!(r, Err(FetchError::Other(FetchError::AllSeen.into_message())));
}

#[test]
fn try_topics_moves_on_when_topic_is_empty() {
    // в первой категории всё уже было, во второй пусто, в третьей нашлось
    let mut asked = Vec::new();
    let r = try_topics(["nature", "space", "sea", "city"], |t| {
        asked.push(t);
        match t {
            "nature" => Err(FetchError::AllSeen),
            "space" => Err(FetchError::NotFound),
            _ => Ok(PathBuf::from(format!("{t}.jpg"))),
        }
    });
    assert_eq!(r, Ok(PathBuf::from("sea.jpg")));
    assert_eq!(asked, vec!["nature", "space", "sea"]);
}

#[test]
fn try_topics_gives_up_after_three_and_reports_last() {
    let mut asked = Vec::new();
    let r = try_topics(["a", "b", "c", "d", "e"], |t| {
        asked.push(t);
        // в четвёртой картинка нашлась бы, но до неё не доходим
        match t {
            "a" => Err(FetchError::NotFound),
            "b" => Err(FetchError::NotFound),
            "c" => Err(FetchError::AllSeen),
            _ => Ok(PathBuf::from("late.jpg")),
        }
    });
    assert_eq!(asked, vec!["a", "b", "c"]);
    // ошибка — от последней попытки
    assert_eq!(r, Err(FetchError::AllSeen));
    assert_eq!(TOPIC_TRIES, 3);
}

#[test]
fn try_topics_stops_at_network_error() {
    let mut asked = Vec::new();
    let r = try_topics(["a", "b", "c"], |t| {
        asked.push(t);
        match t {
            "a" => Err(FetchError::AllSeen),
            _ => Err(FetchError::Other("обрыв при скачивании".into())),
        }
    });
    // сеть упала на второй — третью не трогаем, наружу идёт сетевая ошибка, а не «пусто»
    assert_eq!(asked, vec!["a", "b"]);
    assert_eq!(r, Err(FetchError::Other("обрыв при скачивании".into())));
}

#[test]
fn try_topics_single_topic() {
    assert_eq!(try_topics(["a"], |_| Err(FetchError::AllSeen)), Err(FetchError::AllSeen));
    assert_eq!(try_topics(["a"], |_| Ok(PathBuf::from("a.jpg"))), Ok(PathBuf::from("a.jpg")));
}

// --- выбор источника без сети ---

#[test]
fn pick_one_from_own_folder_without_network() {
    let d = TempDir::new("pick-one");
    let folder = d.path().join("folder");
    let cache = d.path().join("cache");
    let favorites = d.path().join("favorites");
    for p in [&folder, &cache, &favorites] {
        fs::create_dir_all(p).unwrap();
    }
    let dirs = Dirs {
        cache,
        folder: folder.clone(),
        favorites: favorites.clone(),
        banned: Vec::new(),
    };
    let mut rng = Rng::new();
    // источник «своя папка», избранное не подмешиваем: Wallhaven в очереди нет вообще
    let cfg = Config {
        source: Source::Folder,
        favorites_mix: 0,
        ..Config::default()
    };

    // пусто и в папке, и в кэше — ошибка называет оба источника по порядку
    // сеть в этом тесте не нужна: любой запрос — ошибка теста
    let mut net = FakeNet::new(Vec::new());
    let cooldown = Cooldown::new();
    let mut api = Api::new(&mut net, &cooldown);
    let err = pick_one(&cfg, &dirs, &[], (1920, 1080), false, &mut rng, &mut api).unwrap_err();
    assert_eq!(
        err,
        format!(
            "{}; {}",
            tr("в своей папке нет картинок"),
            tr("в кэше нет картинок выбранных категорий")
        )
    );

    let mine = folder.join("mine.jpg");
    fs::write(&mine, b"x").unwrap();
    assert_eq!(
        pick_one(&cfg, &dirs, &[], (1920, 1080), false, &mut rng, &mut api),
        Ok(mine.clone())
    );

    // избранное подмешивается всегда (100 %) — берём его, а не свою папку
    let fav = favorites.join("fav.jpg");
    fs::write(&fav, b"x").unwrap();
    let mix = Config {
        source: Source::Folder,
        favorites_mix: 100,
        ..Config::default()
    };
    assert_eq!(pick_one(&mix, &dirs, &[], (1920, 1080), false, &mut rng, &mut api), Ok(fav.clone()));
    // источник «только избранное», и оно уже стоит — повтор допустим
    let only_fav = Config {
        source: Source::Favorites,
        ..Config::default()
    };
    assert_eq!(
        pick_one(
            &only_fav,
            &dirs,
            std::slice::from_ref(&fav),
            (1920, 1080),
            false,
            &mut rng,
            &mut api
        ),
        Ok(fav)
    );
    assert!(
        net.searches.is_empty() && net.downloads.is_empty(),
        "своя папка и избранное — без сети"
    );
}

// --- раскладка по мониторам ---

fn target(monitor: Option<Vec<u16>>, screen: (i32, i32)) -> Target {
    Target { monitor, screen }
}

fn mon(id: &str, left: i32, top: i32, right: i32, bottom: i32) -> DesktopMonitor {
    DesktopMonitor {
        id: crate::util::wide(id),
        rect: RECT { left, top, right, bottom },
    }
}

#[test]
fn plan_targets_same_mode_uses_primary_screen() {
    let mons = [mon("A", 0, 0, 1920, 1080), mon("B", 1920, 0, 4480, 1440)];
    let p = plan_targets(WallMode::Same, &mons, (1920, 1080), None);
    assert_eq!(p.targets, vec![target(None, (1920, 1080))]);
    assert!(!p.span && !p.partial);
    // «только этот монитор» в режиме одинаковых обоев не действует: меняем на всех
    let p = plan_targets(WallMode::Same, &mons, (1920, 1080), Some(&mons[1].id));
    assert_eq!(p.targets, vec![target(None, (1920, 1080))]);
    assert!(!p.partial);
    // Windows не ответила про мониторы — всё равно ставим одну картинку по размеру главного экрана
    for &mode in WallMode::ALL {
        let p = plan_targets(mode, &[], (1366, 768), None);
        assert_eq!(p.targets, vec![target(None, (1366, 768))]);
        assert!(!p.span && !p.partial);
    }
}

#[test]
fn plan_targets_per_monitor() {
    let mons = [mon("A", 0, 0, 1920, 1080), mon("B", 1920, 0, 4480, 1440)];
    let (a, b) = (mons[0].id.clone(), mons[1].id.clone());
    // своя картинка на каждый монитор, по его размеру
    let p = plan_targets(WallMode::PerMonitor, &mons, (1920, 1080), None);
    assert_eq!(
        p.targets,
        vec![target(Some(a.clone()), (1920, 1080)), target(Some(b.clone()), (2560, 1440))]
    );
    assert!(!p.span && !p.partial);
    // только один монитор
    let p = plan_targets(WallMode::PerMonitor, &mons, (1920, 1080), Some(&b));
    assert_eq!(p.targets, vec![target(Some(b.clone()), (2560, 1440))]);
    assert!(p.partial);
    // просили монитор, которого уже нет, — меняем на всех
    let gone = crate::util::wide("GONE");
    let p = plan_targets(WallMode::PerMonitor, &mons, (1920, 1080), Some(&gone));
    assert_eq!(p.targets.len(), 2);
    assert!(!p.partial);
    // монитор один — режим «разные обои» не нужен
    let p = plan_targets(WallMode::PerMonitor, &mons[..1], (1920, 1080), Some(&a));
    assert_eq!(p.targets, vec![target(None, (1920, 1080))]);
    assert!(!p.partial);
}

#[test]
fn plan_targets_span_covers_all_monitors() {
    // второй монитор слева от главного (отрицательные координаты) и ниже ростом
    let mons = [mon("A", 0, 0, 1920, 1080), mon("B", -1280, 56, 0, 1080)];
    let p = plan_targets(WallMode::Span, &mons, (1920, 1080), None);
    assert_eq!(p.targets, vec![target(None, (3200, 1080))]);
    assert!(p.span && !p.partial);
    // один монитор — обычные обои
    let p = plan_targets(WallMode::Span, &mons[..1], (1920, 1080), None);
    assert_eq!(p.targets, vec![target(None, (1920, 1080))]);
    assert!(!p.span);
}

// --- системный объект обоев (только чтение; обои не меняются) ---

#[test]
fn desktop_wallpaper_reads_monitors_and_rejects_bad_ids() {
    let _com = ComGuard::new();
    // на машине без рабочего стола (служба, сборочный сервер) объекта может не быть — тогда проверять нечего
    let Some(d) = DesktopWallpaper::new() else { return };
    for DesktopMonitor { id, rect: r } in d.monitors() {
        // идентификатор — строка с нулём на конце и только на конце; прямоугольник не пустой
        assert_eq!(id.iter().position(|&c| c == 0), Some(id.len() - 1));
        assert!(id.len() > 1);
        assert!(r.right > r.left && r.bottom > r.top);
        // обои монитора: либо нет, либо непустой путь
        if let Some(p) = d.wallpaper_of(&id) {
            assert!(!p.as_os_str().is_empty());
        }
        // тот же идентификатор без нуля на конце до Windows не доходит
        let no_nul = &id[..id.len() - 1];
        assert_eq!(d.wallpaper_of(no_nul), None);
        assert!(!d.set_wallpaper(Some(no_nul), Path::new(r"C:\no-such-picture.jpg")));
    }
    assert_eq!(d.wallpaper_of(&[]), None);
    assert!(!d.set_wallpaper(Some(&[]), Path::new(r"C:\no-such-picture.jpg")));
}

// --- запись файла целиком (временный файл + переименование) ---

#[test]
fn atomic_write_replaces_whole_file() {
    let d = TempDir::new("atomic");
    let f = d.path().join("state.txt");
    write_atomic(&f, b"first").unwrap();
    assert_eq!(fs::read(&f).unwrap(), b"first");
    write_atomic(&f, b"second, longer").unwrap();
    assert_eq!(fs::read(&f).unwrap(), b"second, longer");
    // короче прежнего — хвоста от старого содержимого не остаётся
    write_atomic(&f, b"3").unwrap();
    assert_eq!(fs::read(&f).unwrap(), b"3");
    assert!(!d.has("state.txt.tmp"), "временный файл за собой убираем");
    // папки нет — ошибка, а не паника; мусора не остаётся
    assert!(write_atomic(&d.path().join("нет").join("x.txt"), b"x").is_err());
}

// Запись оборвалась (сбой питания, диск полон) перед последним шагом. Раньше файл писался прямо на
// место и в такой момент оставался пустым или обрезанным; теперь прежнее содержимое цело.
#[test]
fn interrupted_write_keeps_old_file() {
    let d = TempDir::new("atomic-torn");
    let f = d.path().join("state.txt");
    fs::write(&f, "1700000000\nC:\\cache\\old.jpg\n").unwrap();
    let mut seen_tmp = PathBuf::new();
    let res = write_via_tmp(&f, b"new content", |tmp, dst| {
        // к этому мигу новое содержимое целиком лежит рядом, а прежний файл не тронут
        assert_eq!(fs::read(tmp).unwrap(), b"new content");
        assert_eq!(fs::read_to_string(dst).unwrap(), "1700000000\nC:\\cache\\old.jpg\n");
        seen_tmp = tmp.to_path_buf();
        Err(std::io::Error::other("сбой перед переименованием"))
    });
    assert!(res.is_err());
    assert_eq!(fs::read_to_string(&f).unwrap(), "1700000000\nC:\\cache\\old.jpg\n");
    // временное имя — полное имя файла + «.tmp»: у state.txt и state.ini они разные
    assert_eq!(seen_tmp, d.path().join("state.txt.tmp"));
    assert!(!seen_tmp.exists(), "после неудачи временный файл удалён");
}

#[test]
fn blacklist_is_saved_through_temporary_file() {
    let d = TempDir::new("atomic-ban");
    let f = d.path().join("blacklist.txt");
    save_blacklist(&f, &["a".to_string(), "b".to_string()]).unwrap();
    save_blacklist(&f, &["c".to_string()]).unwrap();
    assert_eq!(load_blacklist(&f).unwrap(), vec!["c".to_string()]);
    assert!(!d.has("blacklist.txt.tmp"));
}

// --- один и тот же файл при разном написании пути ---

#[test]
fn same_file_ignores_case_and_slash_kind() {
    assert!(same_file(Path::new("C:\\Cache\\A.JPG"), Path::new("c:/cache/a.jpg")));
    assert!(same_file(Path::new("C:\\Кэш\\Фото.JPG"), Path::new("c:\\кэш\\фото.jpg")));
    assert!(same_file(Path::new("a.jpg"), Path::new("a.jpg")));
    assert!(!same_file(Path::new("C:\\cache\\a.jpg"), Path::new("C:\\cache\\b.jpg")));
    assert!(!same_file(Path::new("C:\\cache\\a.jpg"), Path::new("D:\\cache\\a.jpg")));
    assert!(!same_file(Path::new("C:\\cache\\a.jpg"), Path::new("C:\\cache\\a.png")));
}

// Windows отдаёт путь текущих обоев в своём написании (другой регистр букв, другие косые черты).
// Раньше пути сравнивались буква в букву — и уборка кэша удаляла картинку, которая стоит на столе.
#[test]
fn prune_cache_keeps_current_wallpaper_written_in_other_case() {
    let d = TempDir::new("prune-case");
    d.aged("old-current.jpg", 50);
    d.aged("old.jpg", 40);
    d.aged("new.jpg", 20);
    d.aged("newest.jpg", 10);
    let shouted = d.path().to_string_lossy().to_uppercase().replace('\\', "/");
    let current = PathBuf::from(format!("{shouted}/OLD-CURRENT.JPG"));
    assert_ne!(current, d.path().join("old-current.jpg"));

    prune_cache(d.path(), 2, &[current]);

    assert!(d.has("old-current.jpg"), "текущие обои удалять нельзя, как бы ни был написан путь");
    assert!(!d.has("old.jpg"));
    assert!(d.has("new.jpg") && d.has("newest.jpg"));
}

// --- бережное обращение с Wallhaven: счёт запросов, паузы, остановка при сбое ---

/// Поддельная сеть: отвечает заготовленным, записывает всё, о чём её просили.
struct FakeNet {
    /// Ответы на запросы поиска — по порядку.
    replies: std::collections::VecDeque<Result<String, http::Fail>>,
    /// Ответ, когда заготовленные кончились (None — лишний запрос считается ошибкой теста).
    always: Option<String>,
    /// Чем кончается скачивание (None — удачей: создаётся файл).
    download_fail: Option<http::FailKind>,
    searches: Vec<String>,
    downloads: Vec<String>,
    pauses: Vec<u64>,
    now: u64,
}

impl FakeNet {
    fn new(replies: Vec<Result<String, http::Fail>>) -> Self {
        FakeNet {
            replies: replies.into(),
            always: None,
            download_fail: None,
            searches: Vec::new(),
            downloads: Vec::new(),
            pauses: Vec::new(),
            now: 1_000_000,
        }
    }

    /// На любой запрос — один и тот же ответ.
    fn always(json: String) -> Self {
        FakeNet {
            always: Some(json),
            ..FakeNet::new(Vec::new())
        }
    }
}

impl Net for FakeNet {
    fn search(&mut self, url: &str) -> Result<String, http::Fail> {
        self.searches.push(url.to_string());
        match (self.replies.pop_front(), &self.always) {
            (Some(r), _) => r,
            (None, Some(json)) => Ok(json.clone()),
            (None, None) => panic!("лишний запрос к сети: {url}"),
        }
    }

    fn download(&mut self, url: &str, dst: &Path) -> Result<(), http::Fail> {
        self.downloads.push(url.to_string());
        match self.download_fail {
            Some(kind) => Err(fail(kind)),
            None => fs::write(dst, b"picture").map_err(|e| fail_text(http::FailKind::Other, &e.to_string())),
        }
    }

    fn pause(&mut self, ms: u64) {
        self.pauses.push(ms);
    }

    fn now(&mut self) -> u64 {
        self.now
    }
}

fn fail_text(kind: http::FailKind, text: &str) -> http::Fail {
    http::Fail { kind, text: text.into() }
}

fn fail(kind: http::FailKind) -> http::Fail {
    fail_text(kind, "нет ответа от wallhaven.cc")
}

/// Ответ Wallhaven со страницей картинок.
fn page_json(names: &[&str], last_page: usize) -> String {
    let items: Vec<String> = names
        .iter()
        .map(|n| format!(r#"{{"path":"https:\/\/w.wallhaven.cc\/full\/ab\/{n}"}}"#))
        .collect();
    format!(
        r#"{{"data":[{}],"meta":{{"current_page":1,"last_page":{last_page}}}}}"#,
        items.join(",")
    )
}

/// Настройки: Wallhaven, популярное, заданные категории.
fn wallhaven_cfg(topics: &str) -> Config {
    Config {
        source: Source::Wallhaven,
        sorting: Sorting::Toplist,
        topics: topics.into(),
        query: "forest".into(),
        favorites_mix: 0,
        ..Config::default()
    }
}

#[test]
fn wallhaven_happy_path_is_one_search_and_one_download() {
    let d = TempDir::new("api-ok");
    let dirs = dirs_with_cache(d.path());
    let mut net = FakeNet::new(vec![Ok(page_json(&["wallhaven-aa0001.jpg"], 1))]);
    let cooldown = Cooldown::new();
    let mut api = Api::new(&mut net, &cooldown);
    let got = wallhaven_pick(&wallhaven_cfg(""), &dirs, (1920, 1080), false, &mut Rng::new(), &mut api);
    assert_eq!(got, Ok(d.path().join("wallhaven-aa0001.jpg")));
    assert_eq!(net.searches.len(), 1);
    assert_eq!(net.downloads, vec!["https://w.wallhaven.cc/full/ab/wallhaven-aa0001.jpg"]);
    // перед единственным запросом ждать нечего
    assert!(net.pauses.is_empty());
    assert!(d.has("wallhaven-aa0001.jpg"));
    assert_eq!(read_topics(d.path()), vec![tag("wallhaven-aa0001.jpg", "")]);
    assert!(!cooldown.active(1_000_000));
}

// Все найденные картинки уже были. Раньше в таком случае уходило до 24 запросов подряд без пауз
// (3 категории × 2 варианта размера × 4 страницы); теперь — не больше SEARCH_LIMIT и с паузами.
#[test]
fn wallhaven_searches_are_limited_and_paced() {
    let d = TempDir::new("api-limit");
    d.file("wallhaven-seen01.jpg");
    let dirs = dirs_with_cache(d.path());
    let mut net = FakeNet::always(page_json(&["wallhaven-seen01.jpg"], 5));
    let cooldown = Cooldown::new();
    let mut api = Api::new(&mut net, &cooldown);
    let cfg = wallhaven_cfg("nature,space,sea,city");
    let got = wallhaven_pick(&cfg, &dirs, (5760, 1080), true, &mut Rng::new(), &mut api);
    assert_eq!(got, Err(FetchError::Exhausted));
    // пользователю это то же «новых картинок не нашлось»
    assert_eq!(FetchError::Exhausted.into_message(), FetchError::AllSeen.into_message());
    assert!(
        !FetchError::Exhausted.is_nothing(),
        "исчерпали запросы — другую категорию не пробуем"
    );
    assert!(
        !FetchError::Exhausted.stops_session(),
        "для картинки на соседний монитор счёт начнётся заново"
    );

    // следующая картинка той же смены (соседний монитор): счёт заново, но пауза — и перед первым запросом
    let again = wallhaven_pick(&cfg, &dirs, (1920, 1080), false, &mut Rng::new(), &mut api);
    assert_eq!(again, Err(FetchError::Exhausted));

    assert_eq!(SEARCH_LIMIT, 8);
    assert_eq!(net.searches.len(), 2 * SEARCH_LIMIT as usize);
    assert_eq!(net.pauses, vec![SEARCH_PAUSE_MS; 2 * SEARCH_LIMIT as usize - 1]);
    assert!(net.downloads.is_empty());
    assert!(!cooldown.active(1_000_000), "«всё уже было» — не повод оставлять сервер в покое");
}

// Сервер ответил «слишком много запросов» (429). Раньше программа шла дальше: другие страницы,
// другие категории, картинка для второго монитора — и только продлевала блокировку.
#[test]
fn wallhaven_429_stops_everything_and_starts_cooldown() {
    let d = TempDir::new("api-429");
    let dirs = dirs_with_cache(d.path());
    let cfg = wallhaven_cfg("nature,space,sea");
    let cooldown = Cooldown::new();
    let mut net = FakeNet::new(vec![Err(fail(http::FailKind::TooMany))]);
    let mut api = Api::new(&mut net, &cooldown);
    assert_eq!(
        wallhaven_pick(&cfg, &dirs, (1920, 1080), false, &mut Rng::new(), &mut api),
        Err(FetchError::RateLimited)
    );
    // картинка для второго монитора в этой же смене — в сеть не идём (лишний запрос уронил бы тест)
    assert_eq!(
        wallhaven_pick(&cfg, &dirs, (1920, 1080), false, &mut Rng::new(), &mut api),
        Err(FetchError::RateLimited)
    );
    assert_eq!(net.searches.len(), 1);
    assert!(net.pauses.is_empty() && net.downloads.is_empty());

    // следующая смена обоев (повтор по таймеру, нетерпеливое «Следующие обои») — сервер ещё отдыхает
    let mut soon = FakeNet::new(Vec::new());
    soon.now = 1_000_000 + COOLDOWN_SECS - 1;
    let mut api = Api::new(&mut soon, &cooldown);
    assert_eq!(
        wallhaven_pick(&cfg, &dirs, (1920, 1080), false, &mut Rng::new(), &mut api),
        Err(FetchError::RateLimited)
    );
    assert!(soon.searches.is_empty());

    // срок вышел — спрашиваем снова
    let mut later = FakeNet::new(vec![Ok(page_json(&["wallhaven-aa0002.png"], 1))]);
    later.now = 1_000_000 + COOLDOWN_SECS;
    let mut api = Api::new(&mut later, &cooldown);
    assert_eq!(
        wallhaven_pick(&cfg, &dirs, (1920, 1080), false, &mut Rng::new(), &mut api),
        Ok(d.path().join("wallhaven-aa0002.png"))
    );
    assert_eq!(later.searches.len(), 1);
}

// Сети нет. Раньше «нет ответа» получала каждая страница и каждая категория по очереди
// (каждая — со своим ожиданием), а потом то же самое повторялось для второго монитора.
#[test]
fn wallhaven_network_failure_stops_the_whole_change() {
    let d = TempDir::new("api-down");
    let dirs = dirs_with_cache(d.path());
    let cfg = wallhaven_cfg("nature,space,sea");
    let cooldown = Cooldown::new();
    let mut net = FakeNet::new(vec![Err(fail(http::FailKind::Network))]);
    let mut api = Api::new(&mut net, &cooldown);
    let down = Err(FetchError::Down("нет ответа от wallhaven.cc".into()));
    assert_eq!(wallhaven_pick(&cfg, &dirs, (1920, 1080), false, &mut Rng::new(), &mut api), down);
    assert_eq!(wallhaven_pick(&cfg, &dirs, (2560, 1440), false, &mut Rng::new(), &mut api), down);
    assert_eq!(net.searches.len(), 1);
    // сбой сети — не «слишком много запросов»: следующая смена обоев пробует снова
    assert!(!cooldown.active(1_000_000));
    let mut next = FakeNet::new(vec![Ok(page_json(&["wallhaven-aa0003.jpg"], 1))]);
    let mut api = Api::new(&mut next, &cooldown);
    assert!(wallhaven_pick(&cfg, &dirs, (1920, 1080), false, &mut Rng::new(), &mut api).is_ok());
}

#[test]
fn wallhaven_server_error_and_failed_download_stop_too() {
    let d = TempDir::new("api-500");
    let dirs = dirs_with_cache(d.path());
    let cfg = wallhaven_cfg("nature,space,sea");
    let cooldown = Cooldown::new();
    // сервер отвечает кодом 503 — другие категории получат то же самое
    let mut net = FakeNet::new(vec![Err(fail(http::FailKind::Status(503)))]);
    let mut api = Api::new(&mut net, &cooldown);
    assert!(matches!(
        wallhaven_pick(&cfg, &dirs, (1920, 1080), false, &mut Rng::new(), &mut api),
        Err(FetchError::Down(_))
    ));
    assert_eq!(net.searches.len(), 1);

    // поиск ответил, а картинка не скачалась (обрыв) — тоже останавливаемся, а не ищем другую
    let mut net = FakeNet::always(page_json(&["wallhaven-aa0004.jpg"], 1));
    net.download_fail = Some(http::FailKind::Network);
    let mut api = Api::new(&mut net, &cooldown);
    assert!(matches!(
        wallhaven_pick(&cfg, &dirs, (1920, 1080), false, &mut Rng::new(), &mut api),
        Err(FetchError::Down(_))
    ));
    assert_eq!((net.searches.len(), net.downloads.len()), (1, 1));
    assert!(read_topics(d.path()).is_empty(), "нескачанную картинку в список категорий не пишем");

    // при скачивании сервер попросил подождать — запоминаем это так же, как при поиске
    let mut net = FakeNet::always(page_json(&["wallhaven-aa0005.jpg"], 1));
    net.download_fail = Some(http::FailKind::TooMany);
    let mut api = Api::new(&mut net, &cooldown);
    assert_eq!(
        wallhaven_pick(&cfg, &dirs, (1920, 1080), false, &mut Rng::new(), &mut api),
        Err(FetchError::RateLimited)
    );
    assert!(cooldown.active(1_000_000));
}

// В одной категории пусто — идём в следующую, и это по-прежнему работает (с паузой между запросами).
#[test]
fn wallhaven_empty_topic_moves_to_next_one() {
    let d = TempDir::new("api-next");
    let dirs = dirs_with_cache(d.path());
    let empty = r#"{"data":[],"meta":{"current_page":1,"last_page":1}}"#.to_string();
    let mut net = FakeNet::new(vec![Ok(empty), Ok(page_json(&["wallhaven-aa0006.jpg"], 1))]);
    // первая страница может оказаться «за пределами» (страница всего одна) — тогда запрос повторяется
    net.always = Some(page_json(&["wallhaven-aa0006.jpg"], 1));
    let cooldown = Cooldown::new();
    let mut api = Api::new(&mut net, &cooldown);
    let got = wallhaven_pick(
        &wallhaven_cfg("nature,space"),
        &dirs,
        (1920, 1080),
        false,
        &mut Rng::new(),
        &mut api,
    );
    assert_eq!(got, Ok(d.path().join("wallhaven-aa0006.jpg")));
    assert!(net.searches.len() >= 2 && net.searches.len() <= SEARCH_LIMIT as usize);
    assert_eq!(net.pauses.len(), net.searches.len() - 1);
    assert_eq!(net.downloads.len(), 1);
}

#[test]
fn cooldown_lasts_ninety_seconds() {
    let c = Cooldown::new();
    assert!(!c.active(0) && !c.active(u64::MAX));
    c.start(500);
    assert!(c.active(500) && c.active(500 + COOLDOWN_SECS - 1));
    assert!(!c.active(500 + COOLDOWN_SECS));
    // часы перевели назад — блокировка не вечная, а до того же срока
    assert!(c.active(0));
    assert_eq!(COOLDOWN_SECS, 90);
}

#[test]
fn http_failures_map_to_fetch_errors() {
    assert_eq!(FetchError::from(fail(http::FailKind::TooMany)), FetchError::RateLimited);
    assert_eq!(
        FetchError::from(fail_text(http::FailKind::Network, "обрыв")),
        FetchError::Down("обрыв".into())
    );
    assert_eq!(
        FetchError::from(fail_text(http::FailKind::Status(500), "код 500")),
        FetchError::Down("код 500".into())
    );
    assert_eq!(
        FetchError::from(fail_text(http::FailKind::Other, "диск полон")),
        FetchError::Other("диск полон".into())
    );
    // после этих ошибок в сеть до конца смены не ходим; «диск полон» — дело не в сети
    assert!(FetchError::RateLimited.stops_session());
    assert!(FetchError::Down(String::new()).stops_session());
    for e in [FetchError::AllSeen, FetchError::NotFound, FetchError::Other(String::new())] {
        assert!(!e.stops_session());
    }
    // и другую категорию после них не пробуем
    assert!(!FetchError::RateLimited.is_nothing() && !FetchError::Down(String::new()).is_nothing());
    assert_eq!(
        FetchError::RateLimited.into_message(),
        tr("Wallhaven просит подождать: слишком много запросов")
    );
    assert_eq!(FetchError::Down("нет сети".into()).into_message(), "нет сети");
}

// --- право менять обои (одна смена за раз) ---

// Раньше флаг «смена идёт» проверялся отдельно от его установки: два потока могли оба увидеть
// «свободно» и начать менять обои одновременно. Теперь проверка и занятие — одно действие.
#[test]
fn only_one_wallpaper_change_at_a_time() {
    let first = ChangeGuard::take(0).expect("никто не меняет обои — право свободно");
    // второй желающий (в том числе из другого потока) получает отказ сразу
    assert!(ChangeGuard::take(0).is_none());
    assert!(std::thread::spawn(|| ChangeGuard::take(0).is_none()).join().unwrap());
    // повторная установка тех же обоев в это время ничего не делает и не ждёт
    reapply();
    assert!(ChangeGuard::take(0).is_none(), "reapply не должен снимать чужую отметку");
    drop(first);
    // освободилось (в том числе при панике — отметку снимает Drop)
    let second = ChangeGuard::take(0).expect("право свободно после окончания смены");
    drop(second);
}
