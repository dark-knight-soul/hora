// Смена обоев: выбор картинки (Wallhaven / своя папка / кэш), скачивание и установка.
// Всё это выполняется в отдельном коротком потоке, чтобы не тормозить часы и меню.
use crate::config::{Config, Sorting, Source, WallFit, WallMode};
use crate::http;
use crate::i18n::tr;
use crate::util::{is_image, text_from_bytes, url_encode, wide_os, Rng};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::S_OK;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED,
};
// у системного класса то же имя, что у нашей обёртки ниже, — берём его под другим именем
use windows::Win32::UI::Shell::{DesktopWallpaper as CLSID_DESKTOP_WALLPAPER, IDesktopWallpaper, DESKTOP_WALLPAPER_POSITION};
use windows_sys::Win32::Foundation::RECT;

mod busy;
pub use busy::{tick_ms, BusySince, Claimed};

/// Категория обоев.
#[derive(Debug, PartialEq)]
pub struct Topic {
    id: &'static str,
    title: &'static str,
    query: &'static str,
    categories: &'static str,
}

impl Topic {
    /// По порядку: имя для config.ini, название в меню, слова для поиска на Wallhaven и его разделы
    /// general/anime/people. Нужна только таблице TOPICS — чтобы её строки оставались короткими.
    const fn new(id: &'static str, title: &'static str, query: &'static str, categories: &'static str) -> Topic {
        Topic {
            id,
            title,
            query,
            categories,
        }
    }

    /// Имя для config.ini и cache\topics.txt.
    pub const fn id(&self) -> &'static str {
        self.id
    }

    /// Название в меню (по-русски; перевод — через i18n::tr).
    pub const fn title(&self) -> &'static str {
        self.title
    }

    /// Слова для поиска на Wallhaven (пусто — искать только по разделу).
    pub const fn query(&self) -> &'static str {
        self.query
    }

    /// Разделы Wallhaven general/anime/people, например «100».
    pub const fn categories(&self) -> &'static str {
        self.categories
    }
}

/// Категории обоев.
/// Команды меню для них — menu::Command::Topic (индекс в списке) и Command::Sched (время суток и индекс, до 49 категорий).
pub const TOPICS: [Topic; 34] = [
    Topic::new("nature", "Природа", "nature", "100"),
    Topic::new("mountains", "Горы", "mountains", "100"),
    Topic::new("sea", "Море и пляжи", "sea", "100"),
    Topic::new("forest", "Лес", "forest", "100"),
    Topic::new("sunset", "Закаты", "sunset", "100"),
    Topic::new("winter", "Зима", "winter", "100"),
    Topic::new("space", "Космос", "space", "100"),
    Topic::new("city", "Город", "city", "100"),
    Topic::new("architecture", "Архитектура", "architecture", "100"),
    Topic::new("abstract", "Абстракция", "abstract", "100"),
    Topic::new("minimalism", "Минимализм", "minimalism", "100"),
    Topic::new("dark", "Тёмные", "dark", "100"),
    Topic::new("animals", "Животные", "animals", "100"),
    Topic::new("cars", "Машины", "car", "100"),
    Topic::new("fantasy", "Фэнтези", "fantasy art", "100"),
    Topic::new("digital", "Цифровое искусство", "digital art", "100"),
    Topic::new("games", "Игры", "video games", "100"),
    Topic::new("anime", "Аниме", "", "010"),
    Topic::new("ascii", "ASCII-арт", "ascii", "100"),
    Topic::new("pixel", "Пиксель-арт", "pixel art", "100"),
    Topic::new("cyberpunk", "Киберпанк", "cyberpunk", "100"),
    Topic::new("synthwave", "Ретро и синтвейв", "synthwave", "100"),
    Topic::new("lowpoly", "Low poly", "low poly", "100"),
    Topic::new("flowers", "Цветы", "flowers", "100"),
    Topic::new("lake", "Озёра и реки", "lake", "100"),
    Topic::new("waterfall", "Водопады", "waterfall", "100"),
    Topic::new("desert", "Пустыня", "desert", "100"),
    Topic::new("autumn", "Осень", "autumn", "100"),
    Topic::new("aurora", "Северное сияние", "aurora", "100"),
    Topic::new("clouds", "Небо и облака", "clouds", "100"),
    Topic::new("planets", "Планеты", "planet", "100"),
    Topic::new("japan", "Япония", "Japan", "100"),
    Topic::new("cats", "Кошки", "cats", "100"),
    Topic::new("macro", "Макро", "macro", "100"),
];

/// «Фото»-категории: на Wallhaven поиск по слову («mountains») в общем разделе находит и игровой,
/// и нарисованный арт (Firewatch, пиксель-арт). Для них тег обязателен («+»), а игры и цифровой
/// арт исключены (проверено на живых запросах: остаются фотографии).
const PHOTO_TOPICS: [&str; 20] = [
    "nature",
    "mountains",
    "sea",
    "forest",
    "sunset",
    "winter",
    "city",
    "architecture",
    "animals",
    "cars",
    "flowers",
    "lake",
    "waterfall",
    "desert",
    "autumn",
    "aurora",
    "clouds",
    "japan",
    "cats",
    "macro",
];
const NOT_ART: &str = r#" -"video games" -"video game art" -"pixel art" -"digital art""#;

/// Запрос Wallhaven для категории.
pub fn topic_query(t: &Topic) -> String {
    if PHOTO_TOPICS.contains(&t.id()) {
        format!("+{}{}", t.query(), NOT_ART)
    } else {
        t.query().to_string()
    }
}

/// Какая категория у картинок в кэше: cache\topics.txt, строки «имя_файла<TAB>категория».
/// Нужно запасному пути: без сети берём из кэша только картинки выбранных категорий.
fn topics_file(cache: &Path) -> PathBuf {
    cache.join("topics.txt")
}

/// Запись из topics.txt: файл картинки в кэше и её категория.
#[derive(Debug, PartialEq)]
struct TopicTag {
    file: String,  // имя файла строчными
    topic: String, // id категории (пусто — картинка найдена по своему запросу)
}

/// Разбор topics.txt. Строки без табуляции (обрубок после сбоя, чужой текст) пропускаются.
fn parse_topics(text: &str) -> Vec<TopicTag> {
    text.lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(file, topic)| TopicTag {
            file: file.to_lowercase(),
            topic: topic.to_string(),
        })
        .collect()
}

fn read_topics(cache: &Path) -> Vec<TopicTag> {
    parse_topics(&std::fs::read_to_string(topics_file(cache)).unwrap_or_default())
}

/// Запомнить категорию скачанной картинки: дописать строку в конец topics.txt.
/// Если прошлая запись оборвалась на полуслове (сбой питания) и файл кончается не переводом строки,
/// сначала закрываем обрубок — иначе новая запись приклеилась бы к нему и тоже пропала.
fn remember_topic(cache: &Path, name: &str, topic: &str) {
    use std::io::{Read, Seek, SeekFrom, Write};
    let path = topics_file(cache);
    let res = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(&path)
        .and_then(|mut f| {
            let mut last = *b"\n";
            if f.seek(SeekFrom::End(0))? > 0 {
                f.seek(SeekFrom::End(-1))?;
                f.read_exact(&mut last)?;
            }
            let gap = if last[0] == b'\n' { "" } else { "\n" };
            // одной записью — строка целиком (в режиме дописывания она всегда ложится в конец файла)
            f.write_all(format!("{gap}{}\t{}\n", name.to_lowercase(), topic).as_bytes())
        });
    if let Err(e) = res {
        crate::util::log(&format!("не удалось записать категорию картинки в {}: {e}", path.display()));
    }
}

/// Записать файл целиком так, чтобы сбой посреди записи не оставил обрубок: пишем во временный файл
/// рядом и только потом переименовываем (тот же приём, что у config.ini). Пока переименования не было,
/// прежний файл цел. Временное имя — полное имя + «.tmp», чтобы у соседних файлов оно не совпало.
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    write_via_tmp(path, data, |tmp, dst| std::fs::rename(tmp, dst))
}

/// Сама запись через временный файл; `commit` — последний шаг (переименование). Он вынесен параметром,
/// чтобы тест мог «оборвать» запись прямо перед ним и убедиться, что прежний файл не пострадал.
fn write_via_tmp(path: &Path, data: &[u8], commit: impl FnOnce(&Path, &Path) -> std::io::Result<()>) -> std::io::Result<()> {
    let mut name = path.as_os_str().to_os_string();
    name.push(".tmp");
    let tmp = PathBuf::from(name);
    let res = std::fs::write(&tmp, data).and_then(|()| commit(&tmp, path));
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp); // не получилось — мусор за собой не оставляем
    }
    res
}

/// Список выбранных категорий из строки настроек.
pub fn selected_topics(topics: &str) -> Vec<&'static Topic> {
    let ids: Vec<&str> = topics.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    TOPICS.iter().filter(|t| ids.contains(&t.id())).collect()
}

pub struct Dirs {
    pub cache: PathBuf,
    pub folder: PathBuf,
    pub favorites: PathBuf,  // избранное (копии понравившихся обоев)
    pub banned: Vec<String>, // чёрный список: имена картинок без расширения, строчными
}

/// «Имя» картинки для избранного и чёрного списка: имя файла без расширения, строчными
/// (у Wallhaven это wallhaven-xxxxxx — одно и то же у любой копии).
pub fn key_of(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Имена всех картинок в папке.
pub fn list_keys(dir: &Path) -> Vec<String> {
    list_images(dir).iter().map(|p| key_of(p)).collect()
}

/// Файлы в папке с этим «именем».
pub fn find_by_key(dir: &Path, key: &str) -> Vec<PathBuf> {
    list_images(dir).into_iter().filter(|p| key_of(p) == key).collect()
}

/// Чёрный список из файла: по имени на строку, строки с «;» и «#» — комментарии.
/// Ошибка — только если файл есть, но не прочитался (тогда его нельзя перезаписывать).
pub fn load_blacklist(path: &Path) -> std::io::Result<Vec<String>> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    // Блокнот при «Юникоде» сохраняет в UTF-16 — общий разбор понимает обе кодировки
    let text = text_from_bytes(&bytes);
    Ok(text
        .lines()
        .map(|l| l.trim().trim_start_matches('\u{feff}').to_lowercase())
        .filter(|l| !l.is_empty() && !l.starts_with(';') && !l.starts_with('#'))
        .collect())
}

/// Сохранить чёрный список (через временный файл — сбой не оставит пустой список).
pub fn save_blacklist(path: &Path, list: &[String]) -> std::io::Result<()> {
    let mut s = String::from("; Чёрный список Hora: эти обои больше не показываются.\r\n; По имени файла без расширения на строку. Удалите строку — картинка снова сможет попасться.\r\n");
    for k in list {
        // в имени не должно быть переводов строки и прочих управляющих символов
        let k: String = k.chars().filter(|c| !c.is_control()).collect();
        if !k.is_empty() {
            s += &k;
            s += "\r\n";
        }
    }
    write_atomic(path, s.as_bytes())
}

/// Подключённый монитор, как его знает Windows.
pub struct DesktopMonitor {
    /// Идентификатор монитора для Windows (с нулём на конце).
    pub id: Vec<u16>,
    /// Прямоугольник монитора на рабочем столе.
    pub rect: RECT,
}

/// Что стоит на одном мониторе — по данным самой Windows.
pub struct MonitorWall {
    /// Идентификатор монитора для Windows (с нулём на конце).
    pub id: Vec<u16>,
    /// Прямоугольник монитора на рабочем столе.
    pub rect: RECT,
    /// Файл обоев (None — Windows его не назвала).
    pub file: Option<PathBuf>,
}

pub struct Outcome {
    pub paths: Vec<PathBuf>, // поставленные обои (по одной на монитор или одна на все)
    pub error: Option<String>,
    pub partial: bool, // меняли обои только на одном мониторе — остальные остались прежними
    /// Что после смены стоит на каждом мониторе (по данным Windows) — главному потоку не нужно
    /// самому обращаться к Explorer по COM (если Explorer завис, завис бы и он).
    pub walls: Vec<MonitorWall>,
}

impl Outcome {
    /// Смена не состоялась: ни одной картинки не поставлено, есть только причина.
    fn failed(error: String) -> Self {
        Outcome {
            paths: Vec::new(),
            error: Some(error),
            partial: false,
            walls: Vec::new(),
        }
    }
}

/// Идёт работа с обоями рабочего стола (смена или повторная установка) — вторая в это время не начинается.
/// Отметка со сроком давности: поток, зависший на вызове к Explorer, не запрещает смену обоев навсегда.
static CHANGING: BusySince = BusySince::new();

/// Через сколько работу с обоями считаем зависшей. Обычная смена — секунды; с медленной сетью
/// и несколькими мониторами — минуты (на одну картинку даётся до трёх минут).
pub const CHANGE_STALE_MS: u64 = 10 * 60 * 1000;
// Проверка при сборке: срок давности заведомо больше самой долгой честной смены обоев.
const _: () = assert!(CHANGE_STALE_MS >= 5 * 60 * 1000);

/// Сторож отметки CHANGING: снимает её, когда работа закончилась (в том числе при панике).
struct ChangeGuard(u64);

impl ChangeGuard {
    /// Занять право менять обои. `wait_ms` — сколько подождать, если оно занято (повторная установка
    /// обоев длится доли секунды — её стоит переждать). None — занято, и ждать дальше незачем.
    fn take(wait_ms: u64) -> Option<Self> {
        let mut waited = 0;
        loop {
            if let Some(c) = CHANGING.claim(tick_ms(), CHANGE_STALE_MS) {
                if let Some(ms) = c.stuck_ms {
                    crate::util::log(&format!(
                        "прошлая работа с обоями не закончилась за {} с — считаю её зависшей и начинаю новую",
                        ms / 1000
                    ));
                }
                return Some(ChangeGuard(c.token));
            }
            if waited >= wait_ms {
                return None;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            waited += 100;
        }
    }
}

impl Drop for ChangeGuard {
    fn drop(&mut self) {
        CHANGING.release(self.0);
    }
}

/// Поставить заново те же обои на каждый монитор: Explorer перерисует рабочий стол.
/// Нужно, когда обои сменились, пока стол был закрыт развёрнутыми окнами, — после сворачивания
/// окон Windows иногда показывает прежнюю картинку.
pub fn reapply() {
    // смена обоев в другом потоке ещё идёт — не трогаем (иначе можно вернуть прежнюю картинку).
    // Отметку занимаем и сами: пока мы читаем и ставим картинки, смена обоев не начнётся
    // (раньше флаг только читали — смена могла начаться сразу после проверки).
    let Some(_busy) = ChangeGuard::take(0) else { return };
    let _com = ComGuard::new();
    let Some(d) = DesktopWallpaper::new() else { return };
    for m in d.monitors() {
        if let Some(p) = d.wallpaper_of(&m.id).filter(|p| p.is_file()) {
            d.set_wallpaper(Some(&m.id), &p);
        }
    }
}

/// Что сейчас стоит на каждом мониторе — по данным самой Windows.
pub fn on_monitors() -> Vec<MonitorWall> {
    let _com = ComGuard::new();
    DesktopWallpaper::new().map(|d| d.walls()).unwrap_or_default()
}

#[derive(Clone, Copy, PartialEq)]
enum Src {
    Wallhaven,
    Folder,
    Cache,
    Favorites,
}

/// Куда ставить одну картинку.
#[derive(Debug, PartialEq)]
struct Target {
    /// Монитор (идентификатор для Windows) или None — на все сразу.
    monitor: Option<Vec<u16>>,
    /// Размер экрана, под который подбираем картинку.
    screen: (i32, i32),
}

/// Что делать при смене обоев — решается по режиму и списку мониторов, без обращений к Windows.
struct Plan {
    targets: Vec<Target>,
    span: bool,    // единые обои: одна картинка на весь рабочий стол (все мониторы вместе)
    partial: bool, // меняем только на одном мониторе, остальные остаются прежними
}

/// Раскладывает смену обоев по мониторам. `primary` — размер главного экрана (для режима «одинаковые»),
/// `only` — монитор, на котором просили сменить обои (работает только в режиме «разные обои»).
fn plan_targets(wall_mode: WallMode, mons: &[DesktopMonitor], primary: (i32, i32), only: Option<&[u16]>) -> Plan {
    let span = wall_mode == WallMode::Span && mons.len() > 1;
    let per_monitor = wall_mode == WallMode::PerMonitor && mons.len() > 1;
    // монитор, для которого просили смену, мог пропасть (отключили, вошли по RDP) — тогда меняем все
    let only = only.filter(|o| mons.iter().any(|m| m.id.as_slice() == *o));
    let partial = per_monitor && only.is_some();
    let targets: Vec<Target> = if per_monitor {
        mons.iter()
            .filter(|m| only.map(|o| m.id.as_slice() == o).unwrap_or(true))
            .map(|m| Target {
                monitor: Some(m.id.clone()),
                screen: (m.rect.right - m.rect.left, m.rect.bottom - m.rect.top),
            })
            .collect()
    } else if span {
        // общий прямоугольник всех мониторов
        let (l, t, r, b) = mons.iter().map(|m| m.rect).fold((i32::MAX, i32::MAX, i32::MIN, i32::MIN), |a, m| {
            (a.0.min(m.left), a.1.min(m.top), a.2.max(m.right), a.3.max(m.bottom))
        });
        vec![Target {
            monitor: None,
            screen: (r - l, b - t),
        }]
    } else {
        vec![Target {
            monitor: None,
            screen: primary,
        }]
    };
    Plan { targets, span, partial }
}

/// Главная функция потока: подобрать картинки и поставить их на рабочий стол
/// (одну на все мониторы или, в режиме «разные обои», свою на каждый).
/// only — сменить обои только на этом мониторе (идентификатор из on_monitors), остальные не трогать.
pub fn change(cfg: &Config, dirs: &Dirs, current: &[PathBuf], primary: (i32, i32), only: Option<&[u16]>) -> Outcome {
    // Двум сменам сразу идти нельзя: они ставили бы картинки вперемешку. Повторную установку обоев
    // (reapply) пережидаем — она короткая; а если идёт другая смена — отказываемся.
    let Some(_busy) = ChangeGuard::take(5_000) else {
        return Outcome::failed(tr("смена обоев уже идёт").into());
    };
    let _com = ComGuard::new();
    let mut rng = Rng::new();
    let dw = DesktopWallpaper::new();
    let mons = dw.as_ref().map(|d| d.monitors()).unwrap_or_default();
    let Plan { targets, span, partial } = plan_targets(cfg.wall_mode, &mons, primary, only);
    if let Some(d) = &dw {
        // для единых обоев Windows растягивает картинку на все экраны сразу (режим «расширение»)
        d.set_position(if span { 5 } else { fit_code(cfg.fit) });
    }
    let mut got: Vec<PathBuf> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    // один «сеанс» Wallhaven на всю смену: сбой сети на первом мониторе — для остальных в сеть уже не идём
    let mut net = RealNet;
    let mut api = Api::new(&mut net, &WALLHAVEN_COOLDOWN);
    for Target { monitor, screen } in targets {
        // не повторяем ни текущие, ни только что выбранные для соседнего монитора
        let mut exclude: Vec<PathBuf> = current.to_vec();
        exclude.extend(got.iter().cloned());
        match pick_one(cfg, dirs, &exclude, screen, span, &mut rng, &mut api) {
            Ok(p) => {
                let ok = match &dw {
                    Some(d) => d.set_wallpaper(monitor.as_deref(), &p),
                    None => monitor.is_none() && set_classic(&p),
                };
                if ok {
                    got.push(p);
                } else {
                    errors.push(tr("Windows не принял картинку как обои").into());
                }
            }
            Err(e) => errors.push(e),
        }
    }
    if !got.is_empty() {
        let mut keep: Vec<PathBuf> = got.clone();
        keep.extend(current.iter().cloned());
        prune_cache(&dirs.cache, cfg.cache_keep as usize, &keep);
    }
    let error = if errors.is_empty() { None } else { Some(errors.join("; ")) };
    let walls = dw.as_ref().map(|d| d.walls()).unwrap_or_default();
    Outcome {
        paths: got,
        error,
        partial,
        walls,
    }
}

/// Подбирает одну картинку: из выбранного источника, при неудаче — из запасных.
fn pick_one(
    cfg: &Config,
    dirs: &Dirs,
    exclude: &[PathBuf],
    screen: (i32, i32),
    wide: bool,
    rng: &mut Rng,
    api: &mut Api,
) -> Result<PathBuf, String> {
    let only_fav = cfg.source == Source::Favorites;
    let mut order: Vec<Src> = match cfg.source {
        // только избранное; если оно пустое — обычные источники, чтобы обои всё же сменились
        Source::Favorites => vec![Src::Favorites, Src::Wallhaven, Src::Folder, Src::Cache],
        Source::Folder => vec![Src::Folder, Src::Cache],
        Source::Both => {
            if rng.below(2) == 0 {
                vec![Src::Wallhaven, Src::Folder, Src::Cache]
            } else {
                vec![Src::Folder, Src::Wallhaven, Src::Cache]
            }
        }
        // источник — только Wallhaven: в свою папку не лезем (там может быть что угодно)
        Source::Wallhaven => vec![Src::Wallhaven, Src::Cache],
    };
    // иногда (favorites_mix %) вместо новой картинки показываем что-то из избранного
    if !only_fav && cfg.favorites_mix > 0 && rng.below(100) < cfg.favorites_mix as usize && !list_images(&dirs.favorites).is_empty() {
        order.insert(0, Src::Favorites);
    }
    let mut errors = Vec::new();
    for src in order {
        let got = match src {
            Src::Wallhaven => wallhaven_pick(cfg, dirs, screen, wide, rng, api).map_err(FetchError::into_message),
            Src::Folder => {
                pick_local(&dirs.folder, exclude, &dirs.banned, true, rng).ok_or_else(|| tr("в своей папке нет картинок").to_string())
            }
            Src::Cache => pick_cache(cfg, dirs, exclude, rng).ok_or_else(|| tr("в кэше нет картинок выбранных категорий").to_string()),
            // из избранного повтор текущей допустим, только когда кроме избранного ничего не нужно
            Src::Favorites => pick_local(&dirs.favorites, exclude, &dirs.banned, only_fav, rng)
                .ok_or_else(|| tr("в избранном нет других картинок").to_string()),
        };
        match got {
            Ok(p) => {
                if !errors.is_empty() {
                    crate::util::log(&format!("обои взяты из запасного источника: {}", errors.join("; ")));
                }
                return Ok(p);
            }
            Err(e) => errors.push(e),
        }
    }
    Err(errors.join("; "))
}

/// Картинка из кэша — только из выбранных категорий (если категории не выбраны — любая).
/// Без этого при недоступном Wallhaven вместо «Природы» вставали игры, скачанные раньше.
fn pick_cache(cfg: &Config, dirs: &Dirs, exclude: &[PathBuf], rng: &mut Rng) -> Option<PathBuf> {
    let topics = selected_topics(&cfg.topics);
    if topics.is_empty() {
        return pick_local(&dirs.cache, exclude, &dirs.banned, true, rng);
    }
    let tags = read_topics(&dirs.cache);
    let ok_names: Vec<&str> = tags
        .iter()
        .filter(|tag| topics.iter().any(|t| t.id() == tag.topic))
        .map(|tag| tag.file.as_str())
        .collect();
    let taken: Vec<String> = exclude.iter().map(|p| key_of(p)).collect();
    let mut all: Vec<PathBuf> = list_images(&dirs.cache)
        .into_iter()
        .filter(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            ok_names.contains(&name.as_str()) && !dirs.banned.contains(&key_of(p))
        })
        .collect();
    let rest: Vec<PathBuf> = all.iter().filter(|p| !taken.contains(&key_of(p))).cloned().collect();
    if !rest.is_empty() {
        all = rest;
    }
    if all.is_empty() {
        None
    } else {
        let i = rng.below(all.len());
        Some(all.swap_remove(i))
    }
}

/// Пропорции картинок Wallhaven, ближайшие к экрану. Для экрана, повёрнутого вертикально, —
/// вертикальные (9x16 и другие): раньше таблица была только из горизонтальных, и для такого
/// монитора выходило «4x3» — картинка «лёжа» на «стоячем» экране.
fn ratio_for(w: i32, h: i32) -> &'static str {
    const LANDSCAPE: [(f32, &str); 6] = [
        (16.0 / 9.0, "16x9"),
        (16.0 / 10.0, "16x10"),
        (21.0 / 9.0, "21x9"),
        (32.0 / 9.0, "32x9"),
        (4.0 / 3.0, "4x3"),
        (3.0 / 2.0, "3x2"),
    ];
    const PORTRAIT: [(f32, &str); 3] = [(9.0 / 16.0, "9x16"), (10.0 / 16.0, "10x16"), (9.0 / 18.0, "9x18")];
    if w <= 0 || h <= 0 {
        return "16x9";
    }
    let r = w as f32 / h as f32;
    let table: &[(f32, &str)] = if w < h { &PORTRAIT } else { &LANDSCAPE };
    let mut best = table[0];
    for t in table {
        if (t.0 - r).abs() < (best.0 - r).abs() {
            best = *t;
        }
    }
    best.1
}

/// Наименьшее разрешение картинки для экрана, когда в настройках «авто»: не меньше самого экрана
/// и не меньше 1280x720 (для вертикального экрана — 720x1280, длинной стороной вверх).
fn auto_atleast(screen: (i32, i32)) -> String {
    let (min_w, min_h) = if screen.0 < screen.1 { (720, 1280) } else { (1280, 720) };
    format!("{}x{}", screen.0.max(min_w), screen.1.max(min_h))
}

/// Адрес картинки — только с сервера картинок Wallhaven по https, имя файла — только буквы,
/// цифры, «-» и «_» и расширение jpg/jpeg/png. Так подменённый ответ не сможет записать файл
/// куда-то за пределы кэша (например, в автозагрузку).
fn safe_image_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://w.wallhaven.cc/") else {
        return false;
    };
    let name = rest.rsplit('/').next().unwrap_or("");
    let Some((stem, ext)) = name.rsplit_once('.') else { return false };
    !stem.is_empty()
        && stem.len() <= 64
        && stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png")
}

/// Достаёт все значения "path":"..." из JSON-ответа Wallhaven (полноразмерные картинки).
fn extract_paths(json: &str) -> Vec<String> {
    crate::json::all_strings(json, "path")
}

/// Достаёт число из JSON по ключу, например "last_page":12.
fn json_number(json: &str, key: &str) -> Option<usize> {
    crate::json::find_all(json, key)
        .first()
        .and_then(|v| crate::json::as_uint(v))
        .and_then(|n| usize::try_from(n).ok())
}

/// Почему Wallhaven не дал картинку. Ход программы зависит от вида ошибки, а не от её текста:
/// текст переводится на язык интерфейса и может поменяться, вид — нет.
#[derive(Debug, Clone, PartialEq)]
enum FetchError {
    /// Картинки нашлись, но все уже были (лежат в кэше или в чёрном списке).
    AllSeen,
    /// По этим настройкам сервер ничего не вернул.
    NotFound,
    /// Запросов на одну картинку сделано достаточно — дальше не спрашиваем, чтобы не засыпать сервер.
    Exhausted,
    /// Сервер ответил «слишком много запросов» (HTTP 429) — оставляем его в покое.
    RateLimited,
    /// Сервер недоступен (нет сети, нет ответа, обрыв, код ответа не 200) — готовый текст для пользователя.
    Down(String),
    /// Диск, негодный файл и прочее — готовый текст для пользователя.
    Other(String),
}

impl FetchError {
    /// «Пусто» — в другой категории может повезти. При остальных ошибках (нет сети, сервер просит
    /// подождать) пробовать другую категорию бессмысленно: она упадёт так же, только дольше.
    fn is_nothing(&self) -> bool {
        matches!(self, FetchError::AllSeen | FetchError::NotFound)
    }

    /// После такой ошибки в сеть до конца этой смены обоев не ходим вовсе (ни за другой категорией,
    /// ни за картинкой для соседнего монитора): сервер недоступен или просит подождать.
    fn stops_session(&self) -> bool {
        matches!(self, FetchError::RateLimited | FetchError::Down(_))
    }

    /// Текст для пользователя (на языке интерфейса).
    fn into_message(self) -> String {
        match self {
            FetchError::AllSeen | FetchError::Exhausted => tr("на Wallhaven не нашлось новых картинок (все уже были)").into(),
            FetchError::NotFound => tr("Wallhaven ничего не нашёл по этим настройкам").into(),
            FetchError::RateLimited => tr("Wallhaven просит подождать: слишком много запросов").into(),
            FetchError::Down(e) | FetchError::Other(e) => e,
        }
    }
}

/// Ошибки диска приходят готовым текстом — через «?» они становятся «прочими».
impl From<String> for FetchError {
    fn from(e: String) -> Self {
        FetchError::Other(e)
    }
}

/// Сбой запроса — в вид ошибки подбора: по нему решаем, ходить ли в сеть дальше.
impl From<http::Fail> for FetchError {
    fn from(f: http::Fail) -> Self {
        match f.kind {
            http::FailKind::TooMany => FetchError::RateLimited,
            http::FailKind::Network | http::FailKind::Status(_) => FetchError::Down(f.text),
            http::FailKind::Other => FetchError::Other(f.text),
        }
    }
}

// --- бережное обращение с Wallhaven: счёт запросов, паузы, остановка при сбое ---

/// Сколько запросов поиска делаем ради одной картинки. Раньше их могло быть до 24 подряд
/// (3 категории × 2 варианта размера × 4 страницы) — при сбое сервиса так можно получить блокировку.
const SEARCH_LIMIT: u32 = 8;
/// Пауза между запросами поиска, мс (перед первым запросом смены паузы нет).
const SEARCH_PAUSE_MS: u64 = 400;
/// Сколько секунд не трогаем Wallhaven после ответа «слишком много запросов» (его предел — в минуту).
const COOLDOWN_SECS: u64 = 90;

/// Сеть для подбора картинок. Вынесена в интерфейс, чтобы всю цепочку запросов (счёт, паузы,
/// остановку при сбое) можно было проверить без настоящей сети.
trait Net {
    /// Запрос поиска: адрес → текст ответа (JSON).
    fn search(&mut self, url: &str) -> Result<String, http::Fail>;
    /// Скачать картинку в файл.
    fn download(&mut self, url: &str, dst: &Path) -> Result<(), http::Fail>;
    /// Подождать столько миллисекунд.
    fn pause(&mut self, ms: u64);
    /// Текущее время, секунды (как util::now_unix).
    fn now(&mut self) -> u64;
}

/// Настоящая сеть.
struct RealNet;

impl Net for RealNet {
    fn search(&mut self, url: &str) -> Result<String, http::Fail> {
        http::get_text_ex(url)
    }

    fn download(&mut self, url: &str, dst: &Path) -> Result<(), http::Fail> {
        http::download_ex(url, dst)
    }

    fn pause(&mut self, ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }

    fn now(&mut self) -> u64 {
        crate::util::now_unix()
    }
}

/// До какого времени (секунды, как util::now_unix) не трогаем Wallhaven: он ответил «слишком много
/// запросов». Живёт между сменами обоев — иначе следующая смена (повтор по таймеру или нетерпеливое
/// «Следующие обои») сразу постучалась бы снова и продлила блокировку.
struct Cooldown(std::sync::atomic::AtomicU64);

impl Cooldown {
    const fn new() -> Self {
        Cooldown(std::sync::atomic::AtomicU64::new(0))
    }

    fn start(&self, now: u64) {
        self.0.store(now + COOLDOWN_SECS, std::sync::atomic::Ordering::SeqCst);
    }

    fn active(&self, now: u64) -> bool {
        now < self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

static WALLHAVEN_COOLDOWN: Cooldown = Cooldown::new();

/// Обращения к Wallhaven за одну смену обоев (на все мониторы): считает запросы, держит паузы
/// и после сбоя сети или ответа «слишком много запросов» больше в сеть не ходит.
struct Api<'a> {
    net: &'a mut dyn Net,
    cooldown: &'a Cooldown,
    /// Сколько запросов поиска сделано ради текущей картинки.
    searches: u32,
    /// В этой смене уже был запрос (перед следующим нужна пауза).
    asked: bool,
    /// Почему в сеть больше не ходим (до конца смены).
    stopped: Option<FetchError>,
}

impl<'a> Api<'a> {
    fn new(net: &'a mut dyn Net, cooldown: &'a Cooldown) -> Self {
        Api {
            net,
            cooldown,
            searches: 0,
            asked: false,
            stopped: None,
        }
    }

    /// Начинаем подбирать следующую картинку — счёт запросов заново.
    fn next_picture(&mut self) {
        self.searches = 0;
    }

    /// Запомнить ошибку, после которой в сеть не ходим, и вернуть её же.
    fn fail(&mut self, e: FetchError) -> FetchError {
        if e == FetchError::RateLimited {
            let now = self.net.now();
            self.cooldown.start(now);
        }
        if e.stops_session() {
            self.stopped = Some(e.clone());
        }
        e
    }

    /// Можно ли идти в сеть: не было ли сбоя в этой смене и не просил ли сервер подождать.
    fn check(&mut self) -> Result<(), FetchError> {
        if let Some(e) = &self.stopped {
            return Err(e.clone());
        }
        let now = self.net.now();
        if self.cooldown.active(now) {
            self.stopped = Some(FetchError::RateLimited);
            return Err(FetchError::RateLimited);
        }
        Ok(())
    }

    /// Запрос поиска — с проверками, счётом и паузой.
    fn search(&mut self, url: &str) -> Result<String, FetchError> {
        self.check()?;
        if self.searches >= SEARCH_LIMIT {
            return Err(FetchError::Exhausted);
        }
        if self.asked {
            self.net.pause(SEARCH_PAUSE_MS);
        }
        self.asked = true;
        self.searches += 1;
        let res = self.net.search(url);
        res.map_err(|f| self.fail(f.into()))
    }

    /// Скачать картинку.
    fn download(&mut self, url: &str, dst: &Path) -> Result<(), FetchError> {
        self.check()?;
        let res = self.net.download(url, dst);
        res.map_err(|f| self.fail(f.into()))
    }
}

/// Сколько категорий пробуем за одну смену обоев, прежде чем идти запасным путём.
const TOPIC_TRIES: usize = 3;

/// Картинка с Wallhaven — самостоятельный вызов (проверка загрузки из командной строки).
/// При смене обоев используется wallhaven_pick с общим на все мониторы счётом запросов.
pub fn from_wallhaven(cfg: &Config, dirs: &Dirs, screen: (i32, i32), wide: bool, rng: &mut Rng) -> Result<PathBuf, String> {
    let mut net = RealNet;
    let mut api = Api::new(&mut net, &WALLHAVEN_COOLDOWN);
    wallhaven_pick(cfg, dirs, screen, wide, rng, &mut api).map_err(FetchError::into_message)
}

/// Картинка с Wallhaven. `wide` — для единых обоев на несколько экранов: сначала ищем сверхширокие
/// картинки, если их нет — просто с большим разрешением. Категорий выбрано несколько — если в одной
/// нет ничего нового, пробуем другую (до трёх), и только потом запасной путь. Ошибку сети не повторяем.
fn wallhaven_pick(cfg: &Config, dirs: &Dirs, screen: (i32, i32), wide: bool, rng: &mut Rng, api: &mut Api) -> Result<PathBuf, FetchError> {
    api.next_picture();
    let mut topics = selected_topics(&cfg.topics);
    if topics.is_empty() {
        return wallhaven_one(cfg, dirs, screen, wide, rng, api, None);
    }
    for i in (1..topics.len()).rev() {
        let j = rng.below(i + 1);
        topics.swap(i, j);
    }
    try_topics(topics, |t| wallhaven_one(cfg, dirs, screen, wide, rng, api, Some(t)))
}

/// Перебирает категории (не больше TOPIC_TRIES): «пусто» — берём следующую, любая другая ошибка —
/// сразу выходим. Если пусто везде — возвращаем ошибку последней попытки.
/// `fetch` вынесен параметром, чтобы эту цепочку можно было проверить без сети.
fn try_topics<T>(
    topics: impl IntoIterator<Item = T>,
    mut fetch: impl FnMut(T) -> Result<PathBuf, FetchError>,
) -> Result<PathBuf, FetchError> {
    let mut last = FetchError::NotFound;
    for t in topics.into_iter().take(TOPIC_TRIES) {
        match fetch(t) {
            Ok(p) => return Ok(p),
            Err(e) if e.is_nothing() => last = e,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

/// Что ищем на Wallhaven — одинаково для всех страниц одного запроса.
#[derive(Debug, PartialEq)]
struct Search {
    query: String,
    categories: String,  // general/anime/people, например 100
    top_range: String,   // за какой срок брать популярное
    topic: &'static str, // id категории для cache\topics.txt (пусто — свой запрос)
}

/// Условия поиска: по выбранной категории или, если категорий нет, по своему запросу из настроек.
fn search_terms(cfg: &Config, chosen: Option<&'static Topic>) -> Search {
    match chosen {
        None => Search {
            query: cfg.query.trim().to_string(),
            categories: cfg.categories.clone(),
            top_range: cfg.top_range.clone(),
            topic: "",
        },
        Some(t) => {
            // в узкой категории за месяц бывает всего несколько картинок — берём популярное за год
            let top_range = if cfg.top_range == "1M" {
                "1y".to_string()
            } else {
                cfg.top_range.clone()
            };
            Search {
                query: topic_query(t),
                categories: t.categories().to_string(),
                top_range,
                topic: t.id(),
            }
        }
    }
}

/// Вариант поиска: какие картинки просим у Wallhaven.
#[derive(Debug, PartialEq)]
struct Variant {
    /// Наименьшее разрешение, например «1920x1080».
    atleast: String,
    /// Пропорции через запятую, например «16x9,16x10» (пусто — любые).
    ratios: String,
}

/// Варианты поиска — пробуем по очереди.
fn search_variants(cfg: &Config, screen: (i32, i32), wide: bool) -> Vec<Variant> {
    if wide {
        let h = screen.1.clamp(720, 2160);
        return vec![
            Variant {
                atleast: format!("{}x{}", screen.0.min(3440), h),
                ratios: "21x9,32x9,48x9".to_string(),
            },
            Variant {
                atleast: format!("{}x{}", screen.0.min(3840), h),
                ratios: "16x9,16x10".to_string(),
            },
        ];
    }
    let auto_size = cfg.atleast.eq_ignore_ascii_case("auto") || cfg.atleast.is_empty();
    let atleast = if auto_size { auto_atleast(screen) } else { cfg.atleast.clone() };
    let ratios = if cfg.ratios.eq_ignore_ascii_case("auto") {
        ratio_for(screen.0, screen.1).to_string()
    } else {
        cfg.ratios.clone()
    };
    vec![Variant { atleast, ratios }]
}

/// Адрес поиска Wallhaven без сортировки и номера страницы (они дописываются для каждой попытки).
/// Пустые пропорции и пустой запрос в адрес не попадают.
fn search_base(categories: &str, atleast: &str, ratios: &str, query: &str) -> String {
    let mut base = format!(
        "https://wallhaven.cc/api/v1/search?categories={}&purity=100&atleast={}",
        url_encode(categories),
        url_encode(atleast)
    );
    if !ratios.is_empty() {
        // запятая между пропорциями должна остаться запятой
        base += &format!("&ratios={}", url_encode(ratios).replace("%2C", ","));
    }
    if !query.is_empty() {
        base += &format!("&q={}", url_encode(query));
    }
    base
}

/// Адрес случайной выборки: `seed` — затравка, с ней сервер отдаёт каждый раз другой набор.
fn random_url(base: &str, seed: &str) -> String {
    format!("{base}&sorting=random&seed={seed}")
}

/// Адрес страницы списка популярного за срок `top_range`.
fn toplist_url(base: &str, top_range: &str, page: usize) -> String {
    format!("{base}&sorting=toplist&topRange={}&page={page}", url_encode(top_range))
}

/// Имя файла из адреса картинки (то, что после последнего «/»).
fn file_name_of(url: &str) -> &str {
    url.rsplit('/').next().unwrap_or("")
}

/// Картинка новая: её нет в кэше и она не в чёрном списке.
fn is_fresh(url: &str, cache: &Path, banned: &[String]) -> bool {
    let name = file_name_of(url);
    !name.is_empty() && !cache.join(name).exists() && !banned.contains(&key_of(Path::new(name)))
}

/// Одна попытка: картинка по одной категории (или по своему запросу, если `chosen` — None).
fn wallhaven_one(
    cfg: &Config,
    dirs: &Dirs,
    screen: (i32, i32),
    wide: bool,
    rng: &mut Rng,
    api: &mut Api,
    chosen: Option<&'static Topic>,
) -> Result<PathBuf, FetchError> {
    let random = cfg.sorting == Sorting::Random;
    // категория (выбрал wallhaven_pick); без категорий — свой запрос из настроек
    let Search {
        query,
        categories,
        top_range,
        topic,
    } = search_terms(cfg, chosen);
    let mut all_seen = false;
    for Variant { atleast, ratios } in search_variants(cfg, screen, wide) {
        let base = search_base(&categories, &atleast, &ratios, &query);
        let mut last_page = 0usize; // сколько всего страниц — узнаём из первого ответа
        let mut page = 1usize;
        // несколько попыток: если на странице всё уже было — берём другую
        for attempt in 0..4 {
            let url = if random {
                let seed: String = (0..6)
                    .map(|_| b"abcdefghijklmnopqrstuvwxyz0123456789"[rng.below(36)] as char)
                    .collect();
                random_url(&base, &seed)
            } else {
                // берём случайную страницу из первых восьми (самые популярные)
                page = if last_page == 0 {
                    1 + rng.below(3)
                } else {
                    1 + rng.below(last_page.min(8))
                };
                toplist_url(&base, &top_range, page)
            };
            // сбой сети, «слишком много запросов» или исчерпанный счёт запросов — сразу выходим
            let json = api.search(&url)?;
            last_page = json_number(&json, "last_page").unwrap_or(1).max(1);
            let paths: Vec<String> = extract_paths(&json).into_iter().filter(|p| safe_image_url(p)).collect();
            if paths.is_empty() {
                // пусто: либо страниц больше одной, либо попросили страницу за пределами (у узких
                // категорий страница всего одна) — пробуем ещё раз уже в пределах last_page
                if attempt < 2 && !random && (last_page > 1 || page > last_page) {
                    continue;
                }
                break; // в этом варианте ничего нет — пробуем следующий
            }
            let fresh: Vec<&String> = paths.iter().filter(|p| is_fresh(p, &dirs.cache, &dirs.banned)).collect();
            if fresh.is_empty() {
                all_seen = true;
                continue;
            }
            let pick = fresh[rng.below(fresh.len())];
            let name = file_name_of(pick);
            let dst = dirs.cache.join(name);
            api.download(pick, &dst)?;
            remember_topic(&dirs.cache, name, topic);
            return Ok(dst);
        }
    }
    Err(if all_seen { FetchError::AllSeen } else { FetchError::NotFound })
}

fn list_images(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.is_file() && is_image(p))
                .collect()
        })
        .unwrap_or_default()
}

/// Случайная картинка из папки: не из чёрного списка и, по возможности, не из уже стоящих.
/// repeat — можно ли вернуть уже стоящую, если других нет (одна картинка в папке).
fn pick_local(dir: &Path, exclude: &[PathBuf], banned: &[String], repeat: bool, rng: &mut Rng) -> Option<PathBuf> {
    let mut all: Vec<PathBuf> = list_images(dir).into_iter().filter(|p| !banned.contains(&key_of(p))).collect();
    let taken: Vec<String> = exclude.iter().map(|p| key_of(p)).collect();
    let rest: Vec<PathBuf> = all.iter().filter(|p| !taken.contains(&key_of(p))).cloned().collect();
    if !rest.is_empty() || !repeat {
        all = rest;
    }
    if all.is_empty() {
        None
    } else {
        let i = rng.below(all.len());
        Some(all.swap_remove(i))
    }
}

/// Один и тот же файл? В Windows регистр букв в пути не различается, а «/» и «\\» равноправны:
/// `C:\\Cache\\A.JPG` и `c:/cache/a.jpg` — это один файл.
pub fn same_file(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
    norm(a) == norm(b)
}

/// Оставляет в кэше только `keep` самых свежих файлов; текущие обои (`current`) не удаляет никогда.
fn prune_cache(cache: &Path, keep: usize, current: &[PathBuf]) {
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(cache)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    let p = e.path();
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    if name.starts_with("bg-") {
                        return None; // файлы фона под часами — не наши, их ведёт bg.rs
                    }
                    if p.extension().map(|x| x == "part").unwrap_or(false) {
                        let _ = std::fs::remove_file(&p);
                        return None;
                    }
                    if !is_image(&p) {
                        return None;
                    }
                    Some((e.metadata().ok()?.modified().ok()?, p))
                })
                .collect()
        })
        .unwrap_or_default();
    if files.len() <= keep.max(2) {
        return;
    }
    // сначала самые свежие
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    for (_, p) in files.into_iter().skip(keep.max(2)) {
        // Сравниваем без учёта регистра: путь текущих обоев приходит и от Windows, и из state.txt —
        // буква диска или имя папки там могут быть набраны иначе, чем отдаёт чтение папки. Со строгим
        // сравнением такой файл считался «не текущим» и удалялся — обои пропадали с рабочего стола.
        if !current.iter().any(|c| same_file(c, &p)) {
            let _ = std::fs::remove_file(p);
        }
    }
    // записи о категориях — только для файлов, что остались
    let tags = read_topics(cache);
    if !tags.is_empty() {
        let kept: String = tags
            .iter()
            .filter(|tag| cache.join(&tag.file).exists())
            .map(|tag| format!("{}\t{}\n", tag.file, tag.topic))
            .collect();
        // через временный файл: сбой посреди записи не оставит от списка обрубок
        if let Err(e) = write_atomic(&topics_file(cache), kept.as_bytes()) {
            crate::util::log(&format!("не удалось обновить список категорий кэша: {e}"));
        }
    }
}

// --- установка обоев через COM-интерфейс IDesktopWallpaper (с плавным переходом, по мониторам) ---

/// Инициализация COM на время жизни потока.
/// Второе поле запрещает передавать сторожа в другой поток: закрывать COM нужно там же, где открыли.
pub struct ComGuard(bool, std::marker::PhantomData<*const ()>);
impl ComGuard {
    pub fn new() -> Self {
        // SAFETY: указателей на наши данные вызов не получает (первый параметр зарезервирован — None).
        // На каждый удачный вызов (в том числе «COM здесь уже открыт») нужен парный CoUninitialize —
        // его делает Drop, и в этом же потоке: сторож в другой поток не передаётся (см. поле выше).
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        ComGuard(hr.is_ok(), std::marker::PhantomData)
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: пара к удачному CoInitializeEx из new() в этом же потоке. Обёртки COM-объектов
            // объявляют после сторожа, поэтому они уничтожаются раньше и к закрытому COM не обращаются.
            unsafe { CoUninitialize() };
        }
    }
}

/// Обёртка над системным объектом «обои рабочего стола».
/// Счётчик ссылок ведёт сам IDesktopWallpaper: при уничтожении обёртки объект освобождается.
pub struct DesktopWallpaper(IDesktopWallpaper);

/// Забирает строку, которую COM выделил для нас: копирует её (без нуля на конце) и освобождает память.
///
/// # Safety
/// `p` — либо пустой указатель, либо строка UTF-16 с нулём на конце, выделенная CoTaskMemAlloc
/// (так отдают строки методы IDesktopWallpaper) и ещё не освобождённая. После вызова `p` недействителен.
unsafe fn take_wide(p: PWSTR) -> Option<Vec<u16>> {
    if p.is_null() {
        return None;
    }
    // SAFETY: по условию функции p указывает на строку с нулём на конце; копируем её до освобождения.
    let v = unsafe { p.as_wide() }.to_vec();
    // SAFETY: память выделена CoTaskMemAlloc, владеем ею мы и освобождаем ровно один раз.
    unsafe { CoTaskMemFree(Some(p.0 as *const c_void)) };
    Some(v)
}

impl DesktopWallpaper {
    pub fn new() -> Option<Self> {
        // SAFETY: идентификатор класса — константа, внешнего объекта нет (None). Если COM в этом потоке
        // не открыт (нет ComGuard), вызов просто вернёт ошибку. Полученный указатель принадлежит нам.
        let obj: windows::core::Result<IDesktopWallpaper> =
            unsafe { CoCreateInstance(&CLSID_DESKTOP_WALLPAPER, None, CLSCTX_LOCAL_SERVER | CLSCTX_INPROC_SERVER) };
        obj.ok().map(DesktopWallpaper)
    }

    /// Подключённые мониторы (отключённые, у которых нет прямоугольника, пропущены).
    pub fn monitors(&self) -> Vec<DesktopMonitor> {
        let mut v = Vec::new();
        // SAFETY: self.0 — живой интерфейс (держим ссылку), вызываем в потоке, где он создан.
        let Ok(n) = (unsafe { self.0.GetMonitorDevicePathCount() }) else {
            return v;
        };
        for i in 0..n {
            // SAFETY: то же; номер монитора в пределах только что полученного количества.
            let Ok(p) = (unsafe { self.0.GetMonitorDevicePathAt(i) }) else {
                continue;
            };
            // SAFETY: строку только что выделил для нас COM, больше её никто не освободит.
            let Some(mut id) = (unsafe { take_wide(p) }) else { continue };
            id.push(0);
            let mut r = windows::Win32::Foundation::RECT::default();
            // Для отключённых мониторов Windows отвечает «успех, но прямоугольника нет» (S_FALSE).
            // Удобная обёртка GetMonitorRECT считает это успехом, поэтому зовём метод напрямую
            // и принимаем только точный S_OK — отключённые мониторы пропускаем.
            // SAFETY: self.0 — живой интерфейс, таблица методов — его собственная; id — наша строка
            // с нулём на конце, r — наша переменная; обе живут дольше вызова.
            let hr = unsafe { (Interface::vtable(&self.0).GetMonitorRECT)(Interface::as_raw(&self.0), PCWSTR(id.as_ptr()), &mut r) };
            if hr == S_OK && r.right > r.left && r.bottom > r.top {
                v.push(DesktopMonitor {
                    id,
                    rect: RECT {
                        left: r.left,
                        top: r.top,
                        right: r.right,
                        bottom: r.bottom,
                    },
                });
            }
        }
        v
    }

    /// Что сейчас стоит на каждом подключённом мониторе.
    pub fn walls(&self) -> Vec<MonitorWall> {
        self.monitors()
            .into_iter()
            .map(|DesktopMonitor { id, rect }| {
                let file = self.wallpaper_of(&id);
                MonitorWall { id, rect, file }
            })
            .collect()
    }

    /// Какие обои сейчас стоят на мониторе. `id` — идентификатор из monitors() (с нулём на конце).
    pub fn wallpaper_of(&self, id: &[u16]) -> Option<PathBuf> {
        use std::os::windows::ffi::OsStringExt;
        // без нуля в срезе Windows читала бы память за его концом
        if !id.contains(&0) {
            return None;
        }
        // SAFETY: self.0 — живой интерфейс; id — строка с нулём (проверили выше), живёт дольше вызова.
        let p = unsafe { self.0.GetWallpaper(PCWSTR(id.as_ptr())) }.ok()?;
        // SAFETY: строку только что выделил для нас COM, больше её никто не освободит.
        let w = unsafe { take_wide(p) }?;
        (!w.is_empty()).then(|| PathBuf::from(std::ffi::OsString::from_wide(&w)))
    }

    /// Ставит обои на монитор (None — на все сразу). `id` — идентификатор из monitors().
    pub fn set_wallpaper(&self, id: Option<&[u16]>, path: &Path) -> bool {
        // без нуля в срезе Windows читала бы память за его концом
        if id.is_some_and(|s| !s.contains(&0)) {
            return false;
        }
        let wpath = wide_os(path.as_os_str());
        let monitor = PCWSTR(id.map_or(std::ptr::null(), |s| s.as_ptr()));
        // SAFETY: self.0 — живой интерфейс; monitor — пустой указатель («все мониторы») или строка
        // с нулём (проверили выше); wpath — наша строка с нулём; обе живут дольше вызова.
        unsafe { self.0.SetWallpaper(monitor, PCWSTR(wpath.as_ptr())) }.is_ok()
    }

    pub fn set_position(&self, pos: i32) {
        // SAFETY: self.0 — живой интерфейс; параметр — число, указателей нет.
        // Ошибку не разбираем: неизвестный способ Windows отклонит сама, обои останутся как были.
        let _ = unsafe { self.0.SetPosition(DESKTOP_WALLPAPER_POSITION(pos)) };
    }
}

fn fit_code(fit: WallFit) -> i32 {
    match fit {
        WallFit::Center => 0,
        WallFit::Tile => 1,
        WallFit::Stretch => 2,
        WallFit::Fit => 3,
        WallFit::Fill => 4,
        WallFit::Span => 5,
    }
}

/// Запасной путь — старый системный вызов (одна картинка на все мониторы).
fn set_classic(path: &Path) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let wpath = wide_os(path.as_os_str());
    // SAFETY: wpath — наша строка с нулём на конце, живёт дольше вызова. Windows её только читает
    // (указатель «изменяемый» лишь потому, что параметр общий для разных действий).
    unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            wpath.as_ptr() as *mut c_void,
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        ) != 0
    }
}

/// Меняет только способ растяжения обоев (заполнить/вписать/...), картинки остаются.
pub fn set_fit(fit: WallFit) {
    let _com = ComGuard::new();
    if let Some(d) = DesktopWallpaper::new() {
        d.set_position(fit_code(fit));
    }
}

// Тесты лежат отдельно — в src/wallpaper/tests.rs.
#[cfg(test)]
mod tests;
