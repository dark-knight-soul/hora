// Список видео для живых обоев: своя папка и обои Wallpaper Engine типа «видео».
use std::path::{Path, PathBuf};

#[derive(Clone, PartialEq)]
pub struct VideoItem {
    pub title: String,
    pub path: PathBuf,
    pub we: bool, // из Wallpaper Engine
}

const VIDEO_EXT: [&str; 7] = ["mp4", "webm", "mkv", "mov", "avi", "wmv", "m4v"];

pub fn is_video(p: &Path) -> bool {
    p.extension()
        .map(|e| VIDEO_EXT.contains(&e.to_string_lossy().to_lowercase().as_str()))
        .unwrap_or(false)
}

/// Все видео: из своей папки и (по желанию) обои Wallpaper Engine типа «видео».
pub fn scan(folder: &Path, own: bool, we: bool) -> Vec<VideoItem> {
    scan_in(folder, own, &if we { we_dirs() } else { Vec::new() })
}

/// То же, но папки Wallpaper Engine заданы явно: в каждой лежат папки проектов с project.json.
fn scan_in(folder: &Path, own: bool, we_dirs: &[PathBuf]) -> Vec<VideoItem> {
    let mut v = Vec::new();
    if own {
        if let Ok(rd) = std::fs::read_dir(folder) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_file() && is_video(&p) {
                    let title = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    v.push(VideoItem { title, path: p, we: false });
                }
            }
        }
    }
    for dir in we_dirs {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        for e in rd.flatten() {
            if let Some(item) = we_item(&e.path()) {
                v.push(item);
            }
        }
    }
    v.sort_by_key(|a| a.title.to_lowercase());
    // Один и тот же файл оставляем один раз. Сравнивать соседей (dedup) здесь нельзя: список отсортирован
    // по названию, а не по пути, и между двумя копиями может встать другое видео с тем же названием.
    // К тому же одна и та же папка приходит записанной по-разному (см. path_key).
    let mut seen = std::collections::HashSet::new();
    v.retain(|item| seen.insert(path_key(&item.path)));
    v
}

/// Путь в виде, пригодном для вопроса «это тот же файл?»: Windows не различает в путях большие
/// и маленькие буквы и принимает обе косые черты. Steam как раз пишет свою папку в реестре
/// маленькими буквами и с прямыми косыми («c:/program files (x86)/steam»), а в libraryfolders.vdf —
/// как на диске; без приведения к одному виду каждое видео из неё попадало в список дважды.
fn path_key(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// Папки, где Wallpaper Engine хранит обои: подписки из мастерской Steam (431960) и свои проекты.
fn we_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for lib in steam_libraries() {
        out.push(lib.join("steamapps").join("workshop").join("content").join("431960"));
        let we = lib.join("steamapps").join("common").join("wallpaper_engine").join("projects");
        out.push(we.join("myprojects"));
        out.push(we.join("defaultprojects"));
    }
    out.retain(|p| p.is_dir());
    out
}

/// Библиотеки Steam: основная папка (из реестра) и дополнительные (из libraryfolders.vdf).
fn steam_libraries() -> Vec<PathBuf> {
    let mut libs: Vec<PathBuf> = Vec::new();
    let Some(steam) = reg_string("Software\\Valve\\Steam", "SteamPath") else {
        return libs;
    };
    let steam = PathBuf::from(steam.replace('/', "\\"));
    libs.push(steam.clone());
    if let Ok(t) = std::fs::read_to_string(steam.join("steamapps").join("libraryfolders.vdf")) {
        for p in vdf_paths(&t) {
            // основная папка есть и в этом файле, но бывает записана другими буквами — сравниваем по ключу
            if !libs.iter().any(|l| path_key(l) == path_key(&p)) {
                libs.push(p);
            }
        }
    }
    libs
}

/// Пути библиотек из файла libraryfolders.vdf: строки вида  "path"  "D:\\SteamLibrary".
fn vdf_paths(text: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("\"path\"") {
            let val = rest.trim().trim_matches('"').replace("\\\\", "\\");
            out.push(PathBuf::from(val));
        }
    }
    out
}

fn reg_string(key: &str, name: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::*;
    // SAFETY: имена ключа и значения — строки UTF-16 с нулём, живут до конца функции. Первый вызов только
    // узнаёт размер (в байтах); буфер под второй — не меньше этого размера (size/2 + 1 знаков по 2 байта),
    // и его размер передан системе тем же числом, так что за край она не запишет.
    unsafe {
        let (k, n) = (crate::util::wide(key), crate::util::wide(name));
        let mut size: u32 = 0;
        if RegGetValueW(
            HKEY_CURRENT_USER,
            k.as_ptr(),
            n.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        ) != 0
            || size == 0
        {
            return None;
        }
        let mut buf = vec![0u16; (size as usize / 2) + 1];
        if RegGetValueW(
            HKEY_CURRENT_USER,
            k.as_ptr(),
            n.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut _,
            &mut size,
        ) != 0
        {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

/// Обои Wallpaper Engine из папки проекта — только тип «видео» (сцены и веб-страницы
/// показывает лишь сам Wallpaper Engine).
fn we_item(dir: &Path) -> Option<VideoItem> {
    let pj = dir.join("project.json");
    if std::fs::metadata(&pj).ok()?.len() > 1 << 20 {
        return None;
    }
    let json = std::fs::read_to_string(pj).ok()?;
    let types = json_values(&json, "type");
    if !types.iter().any(|t| t.eq_ignore_ascii_case("video")) {
        return None;
    }
    let file = json_values(&json, "file").into_iter().next()?;
    // имя файла — только внутри папки проекта (без «..» и полных путей)
    let rel = Path::new(&file);
    if rel.is_absolute() || rel.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
        return None;
    }
    let path = dir.join(rel);
    if !path.is_file() || !is_video(&path) {
        return None;
    }
    let title = json_values(&json, "title")
        .into_iter()
        .next()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    Some(VideoItem {
        title: title.chars().filter(|c| !c.is_control()).take(80).collect(),
        path,
        we: true,
    })
}

/// Все строковые значения ключа в project.json, на любой глубине (читает общий модуль json).
/// Перевод строки и табуляция внутри значения становятся пробелом: названия показываются одной строкой.
fn json_values(json: &str, key: &str) -> Vec<String> {
    let found = crate::json::all_strings(json, key);
    found.into_iter().map(|s| s.replace(['\n', '\t'], " ")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Временная папка теста: своя у каждого теста и процесса, в конце удаляется (даже если тест упал).
    struct Tmp(PathBuf);

    impl Tmp {
        fn new(name: &str) -> Tmp {
            let dir = std::env::temp_dir().join(format!("hora-live-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Tmp(dir)
        }
        fn file(&self, rel: &str, text: &str) -> PathBuf {
            let p = self.0.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
            p
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn titles(v: &[VideoItem]) -> Vec<&str> {
        v.iter().map(|i| i.title.as_str()).collect()
    }

    #[test]
    fn json() {
        let j = r#"{ "file" : "clip.mp4", "general" : { "properties" : { "c" : { "type" : "color", "text" : "Цвет" } } },
            "title" : "Ночной \"город\" Д", "type" : "Video" }"#;
        assert_eq!(json_values(j, "type"), vec!["color".to_string(), "Video".to_string()]);
        assert_eq!(json_values(j, "title"), vec!["Ночной \"город\" Д".to_string()]);
        assert_eq!(json_values(j, "file"), vec!["clip.mp4".to_string()]);
    }

    #[test]
    fn json_odd_input() {
        // ключа нет, значение не строка, оборванная строка — без падения
        assert!(json_values("{}", "file").is_empty());
        assert!(json_values(r#"{"file": 5, "file": null, "file": ["a"]}"#, "file").is_empty());
        // оборванная строка значением не считается (общее правило модуля json): половина имени
        // файла — не имя файла. Раньше здесь получались «оборва» и «a».
        assert!(json_values(r#"{"file":"оборва"#, "file").is_empty());
        assert!(json_values(r#"{"file":"a\"#, "file").is_empty());
        // то же слово внутри чужого значения ключом не считается
        assert_eq!(
            json_values(r#"{"description":"set \"type\":\"video\" here","type":"scene"}"#, "type"),
            ["scene"]
        );
        // \uXXXX превращается в знак, перевод строки и табуляция — в пробел
        assert_eq!(
            json_values(r#"{"title":"\u041c\u043e\u0440\u0435\n2\t3 \\ \/"}"#, "title"),
            ["Море 2 3 \\ /"]
        );
        // неверный код знака пропускается
        assert_eq!(json_values(r#"{"title":"a\uZZZZb"}"#, "title"), ["ab"]);
        // имя ключа должно совпасть целиком (с кавычками)
        assert!(json_values(r#"{"filename":"x.mp4"}"#, "file").is_empty());
    }

    #[test]
    fn video_by_extension() {
        for name in [
            "a.mp4",
            "a.MP4",
            "a.WebM",
            "a.mkv",
            "a.mov",
            "a.avi",
            "a.wmv",
            "a.m4v",
            "C:\\Видео\\клип.серия.mp4",
        ] {
            assert!(is_video(Path::new(name)), "{name}");
        }
        for name in ["a.txt", "a.mp3", "a.jpg", "mp4", "a", "a.mp4.part", ".mp4", "a.mp4 ", ""] {
            assert!(!is_video(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn we_project() {
        let base = std::env::temp_dir().join(format!("wc-we-test-{}", std::process::id()));
        let ok = base.join("1");
        let scene = base.join("2");
        let evil = base.join("3");
        for d in [&ok, &scene, &evil] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(ok.join("v.mp4"), b"x").unwrap();
        std::fs::write(ok.join("project.json"), r#"{"file":"v.mp4","title":"Море","type":"video"}"#).unwrap();
        std::fs::write(
            scene.join("project.json"),
            r#"{"file":"scene.json","title":"Сцена","type":"scene"}"#,
        )
        .unwrap();
        // путь «..\1\v.mp4» ведёт к настоящему файлу соседнего проекта: отказ должен быть именно из-за «..»,
        // а не потому, что файла нет. В JSON обратная черта пишется удвоенной; косая черта — тот же путь.
        std::fs::write(
            evil.join("project.json"),
            r#"{"file":"..\\1\\v.mp4","title":"Хитрый","type":"video"}"#,
        )
        .unwrap();
        assert!(evil.join("..\\1\\v.mp4").is_file(), "файл по этому пути есть");
        let a = we_item(&ok).expect("видео-обои должны найтись");
        assert_eq!((a.title.as_str(), a.we), ("Море", true));
        assert!(we_item(&scene).is_none(), "сцены не поддерживаем");
        assert!(we_item(&evil).is_none(), "путь за пределы папки проекта запрещён");
        std::fs::write(
            evil.join("project.json"),
            r#"{"file":"../1/v.mp4","title":"Хитрый","type":"video"}"#,
        )
        .unwrap();
        assert!(we_item(&evil).is_none(), "и с косой чертой тоже");
        // полный путь к чужому файлу — тоже отказ
        let full = ok.join("v.mp4").to_string_lossy().replace('\\', "/");
        std::fs::write(evil.join("project.json"), format!(r#"{{"file":"{full}","type":"video"}}"#)).unwrap();
        assert!(we_item(&evil).is_none(), "полный путь запрещён");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn we_project_details() {
        let t = Tmp::new("we-details");
        // без названия — берётся имя папки проекта
        t.file("12345/clip.webm", "x");
        t.file("12345/project.json", r#"{"file":"clip.webm","type":"Video"}"#);
        let item = we_item(&t.0.join("12345")).unwrap();
        assert_eq!(
            (item.title.as_str(), item.path.clone(), item.we),
            ("12345", t.0.join("12345").join("clip.webm"), true)
        );
        // пустое название — тоже имя папки; длинное обрезается до 80 знаков, управляющие знаки убираются
        t.file("blank/v.mp4", "x");
        t.file("blank/project.json", r#"{"file":"v.mp4","title":"   ","type":"video"}"#);
        assert_eq!(we_item(&t.0.join("blank")).unwrap().title, "blank");
        t.file("long/v.mp4", "x");
        t.file(
            "long/project.json",
            &format!(r#"{{"file":"v.mp4","title":"{}\u0007","type":"video"}}"#, "Я".repeat(200)),
        );
        assert_eq!(we_item(&t.0.join("long")).unwrap().title, "Я".repeat(80));
        // файла видео нет; файл не видео; полный путь; нет project.json; огромный project.json
        t.file("nofile/project.json", r#"{"file":"v.mp4","type":"video"}"#);
        t.file("notvideo/v.exe", "x");
        t.file("notvideo/project.json", r#"{"file":"v.exe","type":"video"}"#);
        let outside = t.file("outside.mp4", "x");
        t.file(
            "abs/project.json",
            &format!(
                r#"{{"file":"{}","type":"video"}}"#,
                outside.display().to_string().replace('\\', "\\\\")
            ),
        );
        t.file("empty/readme.txt", "x");
        t.file("huge/v.mp4", "x");
        t.file(
            "huge/project.json",
            &format!(r#"{{"file":"v.mp4","type":"video","pad":"{}"}}"#, "x".repeat((1 << 20) + 10)),
        );
        for name in ["nofile", "notvideo", "abs", "empty", "huge", "нет такой папки"] {
            assert!(we_item(&t.0.join(name)).is_none(), "проект «{name}» показываться не должен");
        }
    }

    // своя папка: только файлы-видео, без вложенных папок, по алфавиту без учёта регистра
    #[test]
    fn scan_own_folder() {
        let t = Tmp::new("own");
        for name in [
            "beta.mp4",
            "Alpha.MKV",
            "гамма.webm",
            "notes.txt",
            "song.mp3",
            "noext",
            "clip.mp4.part",
        ] {
            t.file(name, "x");
        }
        t.file("nested/inner.mp4", "x");
        std::fs::create_dir_all(t.0.join("folder.mp4")).unwrap(); // папка с «видео»-именем — не видео
        let v = scan(&t.0, true, false);
        assert_eq!(titles(&v), ["Alpha", "beta", "гамма"]);
        assert!(v.iter().all(|i| !i.we));
        assert_eq!(v[0].path, t.0.join("Alpha.MKV"));
        // свою папку можно не показывать; папки может и не быть
        assert!(scan(&t.0, false, false).is_empty());
        assert!(scan(&t.0.join("нет такой"), true, false).is_empty());
        assert!(scan_in(&t.0.join("нет такой"), true, &[t.0.join("и такой нет")]).is_empty());
    }

    // вместе с Wallpaper Engine: в его папке лежат папки проектов с project.json
    #[test]
    fn scan_with_wallpaper_engine() {
        let t = Tmp::new("we-scan");
        t.file("own/beta.mp4", "x");
        t.file("own/Яблоко.avi", "x");
        t.file("we/111/v.mp4", "x");
        t.file("we/111/project.json", r#"{"file":"v.mp4","title":"Аврора","type":"video"}"#);
        t.file("we/222/project.json", r#"{"file":"scene.json","title":"Сцена","type":"scene"}"#);
        t.file("we/333/movie.webm", "x");
        t.file("we/333/project.json", r#"{"file":"movie.webm","title":"closer","type":"Video"}"#);
        t.file("we/readme.txt", "файл рядом с проектами");
        t.file("we2/444/v.mkv", "x");
        t.file("we2/444/project.json", r#"{"file":"v.mkv","title":"Берег","type":"video"}"#);
        let we_dirs = [t.0.join("we"), t.0.join("we2"), t.0.join("нет такой")];
        let v = scan_in(&t.0.join("own"), true, &we_dirs);
        assert_eq!(titles(&v), ["beta", "closer", "Аврора", "Берег", "Яблоко"]);
        assert_eq!(v.iter().map(|i| i.we).collect::<Vec<_>>(), [false, true, true, true, false]);
        assert_eq!(v[1].path, t.0.join("we").join("333").join("movie.webm"));
        // только Wallpaper Engine, без своей папки
        assert_eq!(titles(&scan_in(&t.0.join("own"), false, &we_dirs)), ["closer", "Аврора", "Берег"]);
        // одна и та же папка дважды — видео в списке один раз
        let twice = [t.0.join("we"), t.0.join("we")];
        assert_eq!(titles(&scan_in(&t.0.join("own"), false, &twice)), ["closer", "Аврора"]);
    }

    // Повторы убираются, даже когда между ними встало другое видео с тем же названием: после
    // сортировки по названию копии одного файла не обязательно соседи.
    #[test]
    fn duplicates_are_removed_even_when_not_adjacent() {
        let t = Tmp::new("dedup-apart");
        t.file("a/1/v.mp4", "x");
        t.file("a/1/project.json", r#"{"file":"v.mp4","title":"Море","type":"video"}"#);
        t.file("b/2/v.mp4", "x");
        t.file("b/2/project.json", r#"{"file":"v.mp4","title":"Море","type":"video"}"#);
        // папка «a» пришла дважды, а между её копиями — папка «b» с тёзкой: порядок после сортировки
        // по названию — a, b, a
        let dirs = [t.0.join("a"), t.0.join("b"), t.0.join("a")];
        let v = scan_in(&t.0, false, &dirs);
        assert_eq!(titles(&v), ["Море", "Море"]);
        assert_eq!(
            v.iter().map(|i| i.path.clone()).collect::<Vec<_>>(),
            [t.0.join("a").join("1").join("v.mp4"), t.0.join("b").join("2").join("v.mp4")]
        );
        // тёзки из разных папок — разные видео, оба остаются
        assert_eq!(scan_in(&t.0, false, &[t.0.join("a"), t.0.join("b")]).len(), 2);
    }

    // Одна и та же папка, записанная по-разному (так Steam пишет её в реестре и в libraryfolders.vdf):
    // другими буквами и с другой косой чертой — это всё равно те же файлы.
    #[test]
    fn duplicates_differing_in_case_and_slashes_are_removed() {
        let t = Tmp::new("dedup-case");
        t.file("We/111/Clip.mp4", "x");
        t.file("We/111/project.json", r#"{"file":"Clip.mp4","title":"Аврора","type":"video"}"#);
        t.file("own/Beta.mp4", "x");
        let base = t.0.to_string_lossy().into_owned();
        let dirs = [
            t.0.join("We"),
            PathBuf::from(format!("{}\\WE", base.to_uppercase())),
            PathBuf::from(format!("{}/we", base.to_lowercase().replace('\\', "/"))),
        ];
        let v = scan_in(&t.0.join("own"), true, &dirs);
        assert_eq!(titles(&v), ["Beta", "Аврора"]);
        // остаётся первая из копий — с путём, каким он пришёл первым
        assert_eq!(v[1].path, t.0.join("We").join("111").join("Clip.mp4"));
        assert_eq!(
            path_key(Path::new("C:/Program Files/Steam")),
            path_key(Path::new(r"c:\program files\STEAM"))
        );
        assert_ne!(path_key(Path::new(r"C:\a\b.mp4")), path_key(Path::new(r"C:\a\c.mp4")));
    }

    #[test]
    fn steam_library_paths() {
        // так выглядит настоящий файл: табуляции, а обратные косые в путях удвоены
        let vdf = r#""libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
	}
	"1"
	{
		"path"		"D:\\Игры\\SteamLibrary"
		"apps"
		{
			"431960"		"123"
		}
	}
}
"#;
        assert_eq!(
            vdf_paths(vdf),
            [
                PathBuf::from("C:\\Program Files (x86)\\Steam"),
                PathBuf::from("D:\\Игры\\SteamLibrary")
            ]
        );
        assert!(vdf_paths("").is_empty());
        assert!(vdf_paths("\"paths\" нет\n\"label\" \"x\"").len() <= 1);
        assert!(vdf_paths("\"label\" \"path\"").is_empty());
    }

    // реестр и диск настоящие: проверяем только, что поиск папок не падает и отдаёт существующие папки
    #[test]
    fn real_steam_lookup_is_safe() {
        assert!(we_dirs().iter().all(|p| p.is_dir()));
        assert!(reg_string("Software\\Hora\\Нет такого ключа", "Нет").is_none());
    }
}
