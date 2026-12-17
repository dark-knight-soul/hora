// Настройки: простой INI-файл config.ini в папке данных программы (util::app_dir).
// Файл можно править руками — программа сама заметит изменения и применит их.
use std::path::Path;
use std::str::FromStr;

// Перечисления настроек «один вариант из нескольких» и их слова для файла.
mod choices;
pub use choices::*;

/// Особое значение цвета: подбирать светлый/тёмный текст по яркости обоев под часами.
pub const COLOR_AUTO: u32 = 0xFF00_0000;

#[derive(Clone, PartialEq)]
pub struct Config {
    // --- обои ---
    pub source: Source,    // wallhaven | folder | both | favorites
    pub interval_min: u32, // 0 = не менять автоматически
    pub paused: bool,
    pub wall_mode: WallMode,      // same (одинаковые) | per_monitor (разные) | span (единые на все экраны)
    pub folder: String,           // пусто = папка wallpapers рядом с программой
    pub topics: String,           // выбранные категории через запятую (nature,space…); пусто = query
    pub schedule: bool,           // свои категории на каждое время суток
    pub schedule_hours: String,   // когда начинаются утро, день, вечер и ночь: 6,12,18,23
    pub topics_slot: [String; 4], // категории утра, дня, вечера и ночи (пусто — как основные)
    pub query: String,            // теги для поиска на Wallhaven
    pub sorting: Sorting,         // toplist | random
    pub top_range: String,        // 1d 3d 1w 1M 3M 6M 1y
    pub categories: String,       // general/anime/people, например 100
    pub atleast: String,          // минимальное разрешение, auto = как у монитора
    pub ratios: String,           // пропорции, auto = как у монитора
    pub fit: WallFit,             // fill | fit | stretch | center | tile | span
    pub cache_keep: u32,
    pub favorites_mix: u32, // как часто показывать избранное среди новых обоев, % (0 — никогда)
    pub anim: WallAnim,     // none | fade | slide | wipe | circle | blinds | random
    pub anim_ms: u32,       // длительность анимации, мс
    // --- часы ---
    pub clock: bool,
    pub clock_monitor: MonitorChoice, // primary | second | all
    pub style: Style, // hero | photo | minimal | pixel | block | split | vertical | words | calendar | outline | poster | line | techno | analog
    pub font: String, // auto | имя шрифта для крупного текста
    pub font2: String, // auto | имя шрифта для мелкого текста
    pub color: u32,   // 0xRRGGBB или COLOR_AUTO
    pub opacity: u32, // 10..100
    pub scale: u32,   // проценты, 100 = обычный размер
    pub position: Position, // center | top | bottom | left | right | top-left | ...
    pub offset_x: i32, // сдвиг в процентах ширины экрана
    pub offset_y: i32, // сдвиг в процентах высоты экрана
    pub seconds: bool,
    pub pixel_glow: bool,        // «Пиксельное табло»: мягкое свечение вокруг точек
    pub blink_colon: bool,       // «Пиксельное табло» и «Блочный пиксель»: двоеточие мигает раз в секунду
    pub lang: Lang,              // ru | en
    pub time_format: TimeFormat, // auto | 24 | 12
    pub shadow: bool,
    pub backdrop: Backdrop,    // подложка под часами: off | on | auto (только на пёстром фоне)
    pub backdrop_opacity: u32, // непрозрачность подложки, % (100 — сплошная)
    pub ui_theme: UiTheme,     // тема окна настроек: auto | light | dark
    pub ui_lang: UiLang,       // язык окна и меню: auto (как в Windows) | ru | en
    pub update_check: bool,    // раз в день проверять, нет ли новой версии
    pub hotkeys: bool,         // глобальные горячие клавиши
    pub hotkey_next: String,   // следующие обои, например Win+Alt+N
    pub hotkey_fav: String,    // текущие обои — в избранное
    pub hotkey_open: String,   // открыть окно настроек
    pub hotkey_ban: String,    // «больше не показывать» обои под курсором
    /// Не настройка, а подсказка при рисовании: фон под текстом пёстрый — нужен плотный ореол.
    pub halo: bool,
    // --- погода ---
    pub weather: bool,
    pub weather_city: String,
    pub weather_lat: f64,
    pub weather_lon: f64,
    pub weather_position: Position,     // как position у часов
    pub weather_monitor: MonitorChoice, // primary | second | all
    pub weather_scale: u32,             // проценты
    // --- живые обои ---
    pub live: LiveMode,            // off | effects | video
    pub live_effect: LiveEffect,   // snow | rain | stars | leaves | fireflies | weather
    pub live_density: u32,         // 1 мало, 2 средне, 3 много
    pub live_battery: bool,        // замирать при работе от батареи
    pub video_source: VideoSource, // both | folder | we (Wallpaper Engine)
    pub video_folder: String,      // своя папка с видео (пусто = videos рядом с программой)
    pub video: String,             // какое видео сейчас
    pub video_rotate: bool,        // менять видео с тем же интервалом, что и обои
}

impl Default for Config {
    fn default() -> Self {
        Config {
            source: Source::Wallhaven,
            interval_min: 30,
            paused: false,
            wall_mode: WallMode::Same,
            folder: String::new(),
            topics: String::new(),
            schedule: false,
            schedule_hours: "6,12,18,23".into(),
            // утром — светлая природа, вечером — закаты, ночью — тёмное и космос; днём — основные
            topics_slot: [
                "nature,forest,mountains".into(),
                String::new(),
                "sunset,sea,city".into(),
                "space,dark,minimalism".into(),
            ],
            query: String::new(),
            sorting: Sorting::Toplist,
            top_range: "1M".into(),
            categories: "100".into(),
            atleast: "auto".into(),
            ratios: "auto".into(),
            fit: WallFit::Fill,
            cache_keep: 30,
            favorites_mix: 20,
            anim: WallAnim::Fade,
            anim_ms: 900,
            clock: true,
            clock_monitor: MonitorChoice::Primary,
            style: Style::Hero,
            font: "auto".into(),
            font2: "auto".into(),
            color: 0xFFFFFF,
            opacity: 100,
            scale: 100,
            position: Position::Center,
            offset_x: 0,
            offset_y: -4,
            seconds: false,
            pixel_glow: true,
            blink_colon: false,
            lang: if crate::i18n::system_ru() { Lang::Ru } else { Lang::En },
            time_format: TimeFormat::Auto,
            shadow: true,
            backdrop: Backdrop::Off,
            backdrop_opacity: 80,
            ui_theme: UiTheme::Auto,
            ui_lang: UiLang::Auto,
            update_check: true,
            hotkeys: true,
            hotkey_next: "Win+Alt+N".into(),
            hotkey_fav: "Win+Alt+H".into(),  // H — «сердечко» (Win+Alt+F часто занято)
            hotkey_open: "Win+Alt+O".into(), // O — open
            hotkey_ban: "Win+Alt+X".into(),  // X — убрать
            halo: false,
            weather: true,
            weather_city: String::new(),
            weather_lat: 0.0,
            weather_lon: 0.0,
            weather_position: Position::TopRight,
            weather_monitor: MonitorChoice::Primary,
            weather_scale: 100,
            live: LiveMode::Off,
            live_effect: LiveEffect::Snow,
            live_density: 2,
            live_battery: true,
            video_source: VideoSource::Both,
            video_folder: String::new(),
            video: String::new(),
            video_rotate: true,
        }
    }
}

/// Самый длинный период смены обоев — 30 дней. Период дальше переводится в секунды и миллисекунды
/// (таймеры Windows); с этим пределом он помещается в u32 даже в миллисекундах (2 592 000 000).
const INTERVAL_MAX_MIN: u32 = 30 * 24 * 60;

/// Сколько обоев самое большее хранить в кэше. Предел — только защита от опечатки вроде 4000000000;
/// он нарочно щедрый: уменьшенное число стёрло бы с диска скачанные картинки.
const CACHE_KEEP_MAX: u32 = 100_000;

fn parse_bool(v: &str) -> Option<bool> {
    match v.to_lowercase().as_str() {
        "1" | "true" | "yes" | "on" | "да" => Some(true),
        "0" | "false" | "no" | "off" | "нет" => Some(false),
        _ => None,
    }
}

/// Выключатель из файла; непонятное слово — оставить как было.
fn flag(v: &str, old: bool) -> bool {
    parse_bool(v).unwrap_or(old)
}

/// Целое число из файла: необязательный знак и цифры, больше ничего («12.5», «1e3», «0x10» — не числа).
/// Число, которое не помещается даже в i64, — тоже число, просто очень большое: оно упрётся в границу
/// настройки, как и любое другое слишком большое.
fn parse_int(v: &str) -> Option<i64> {
    let (negative, digits) = match v.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, v.strip_prefix('+').unwrap_or(v)),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = digits.parse::<i64>().unwrap_or(i64::MAX);
    Some(if negative { -n } else { n })
}

/// Число настройки в границах lo..=hi. Число за границей (в том числе отрицательное у настройки, где
/// минус не имеет смысла) прижимается к ближайшей границе; не число — остаётся прежнее значение.
/// Одно правило на все числа: человеку не нужно помнить, где опечатка «сбрасывает», а где «поправляет».
fn number(v: &str, old: u32, lo: u32, hi: u32) -> u32 {
    parse_int(v).map_or(old, |n| n.clamp(lo as i64, hi as i64) as u32)
}

/// То же для чисел со знаком (сдвиги влево/вверх записываются с минусом).
fn signed(v: &str, old: i32, lo: i32, hi: i32) -> i32 {
    parse_int(v).map_or(old, |n| n.clamp(lo as i64, hi as i64) as i32)
}

/// Цвет из файла: RRGGBB, с решёткой или без; короткая запись RGB (как в веб-страницах: «#FA0» —
/// это «#FFAA00») и запись с прозрачностью AARRGGBB (прозрачность отбрасываем — у неё своя настройка
/// opacity, а старший байт занят под COLOR_AUTO). Любая другая длина и любые другие знаки — None.
///
/// Почему короткую запись разворачиваем, а не отвергаем: «#FFF» пишут, имея в виду белый, «#000» —
/// чёрный. Раньше обе читались как число (0x000FFF — голубой, 0x000000), а если отвергать — «#000»
/// молча превратился бы в цвет по умолчанию (белый), то есть в прямо противоположное задуманному.
fn parse_color(v: &str) -> Option<u32> {
    if v.eq_ignore_ascii_case("auto") {
        return Some(COLOR_AUTO);
    }
    let hex = v.strip_prefix('#').unwrap_or(v);
    // from_str_radix принял бы и знак («+FFFFF»), поэтому цифры проверяем сами
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let x = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        // каждая цифра повторяется: F → FF (умножение на 0x11)
        3 => Some((((x >> 8) & 0xF) * 0x11_0000) | (((x >> 4) & 0xF) * 0x1100) | ((x & 0xF) * 0x11)),
        6 | 8 => Some(x & 0xFF_FFFF),
        _ => None,
    }
}

/// Список категорий: строчными буквами и без пробелов (их ставят после запятых).
fn topic_list(v: &str) -> String {
    v.to_lowercase().replace(' ', "")
}

/// Слово из файла → вариант настройки. Регистр букв не важен; незнакомое слово — вариант «для незнакомых»
/// (Default перечисления, см. choices.rs). Именно он, а не «как было строкой выше»: так вели себя
/// и прежние версии, где слово хранилось как есть и не подходило ни под одну ветку кода.
fn word<T: FromStr + Default>(v: &str) -> T {
    v.to_lowercase().parse().unwrap_or_default()
}

fn b(v: bool) -> &'static str {
    if v {
        "1"
    } else {
        "0"
    }
}

/// Строка config.ini → (ключ строчными буквами, значение без пробелов по краям).
/// None — в строке нет настройки: пустая, комментарий, заголовок раздела или нет знака «=».
fn key_value(raw: &str) -> Option<(String, &str)> {
    let line = raw.trim().trim_start_matches('\u{feff}');
    if line.is_empty() || line.starts_with(';') || line.starts_with('#') || line.starts_with('[') {
        return None;
    }
    let (k, v) = line.split_once('=')?;
    let k = k.trim().to_lowercase();
    // комментарий в конце строки после « ;» (кроме путей и текстов — там «;» может быть частью значения)
    let free_text = matches!(
        k.as_str(),
        "folder" | "query" | "weather_city" | "font" | "font2" | "video_folder" | "video"
    );
    let v = match v.find(" ;") {
        Some(i) if !free_text => &v[..i],
        _ => v,
    };
    Some((k, v.trim()))
}

/// Время суток для расписания тем.
pub const SLOTS: [&str; 4] = ["Утро", "День", "Вечер", "Ночь"];

impl Config {
    /// Часы начала утра, дня, вечера и ночи. Если в файле что-то не так — 6, 12, 18, 23.
    pub fn slot_hours(&self) -> [u32; 4] {
        let v: Vec<u32> = self.schedule_hours.split(',').filter_map(|s| s.trim().parse().ok()).collect();
        if v.len() == 4 {
            // ночь с полуночи можно записать как 0 или 24
            let h = [v[0], v[1], v[2], if v[3] == 0 { 24 } else { v[3] }];
            if h[0] < h[1] && h[1] < h[2] && h[2] < h[3] && h[3] <= 24 {
                return h;
            }
        }
        [6, 12, 18, 23]
    }

    /// Какое сейчас время суток (0 утро, 1 день, 2 вечер, 3 ночь) для часа 0..23.
    pub fn slot_at(&self, hour: u32) -> usize {
        let h = self.slot_hours();
        if hour >= h[3] || hour < h[0] {
            3
        } else if hour >= h[2] {
            2
        } else if hour >= h[1] {
            1
        } else {
            0
        }
    }

    /// Категории, которые действуют в этот час (с учётом расписания).
    pub fn topics_at(&self, hour: u32) -> &str {
        if self.schedule {
            let t = &self.topics_slot[self.slot_at(hour)];
            if !t.is_empty() {
                return t;
            }
        }
        &self.topics
    }

    /// Настройки из файла; если файла нет или он не читается — по умолчанию.
    pub fn load(path: &Path) -> Config {
        Self::try_load(path).unwrap_or_default()
    }

    /// None — файл не прочитался или пустой (его, возможно, как раз переписывают).
    pub fn try_load(path: &Path) -> Option<Config> {
        let bytes = std::fs::read(path).ok()?;
        if bytes.iter().all(|b| b.is_ascii_whitespace()) {
            return None;
        }
        // Блокнот при «Юникоде» сохраняет в UTF-16 — понимаем и его
        Some(Self::parse(&crate::util::text_from_bytes(&bytes)))
    }

    /// Разбор текста config.ini. Чего в тексте нет или что записано с ошибкой — остаётся по умолчанию:
    /// файл правят руками, и опечатка в одной строке не должна сбрасывать остальные настройки.
    fn parse(text: &str) -> Config {
        let mut c = Config::default();
        for (k, v) in text.lines().filter_map(key_value) {
            c.set(&k, v);
        }
        c
    }

    /// Записывает одну настройку из файла. Заголовки разделов ([clock] и другие) при чтении не важны:
    /// ключ узнаётся по имени, в каком бы месте файла он ни стоял. Незнакомый ключ пропускается.
    fn set(&mut self, k: &str, v: &str) {
        let _known = self.set_wallpaper(k, v)
            || self.set_search(k, v)
            || self.set_clock_look(k, v)
            || self.set_clock_details(k, v)
            || self.set_window(k, v)
            || self.set_weather(k, v)
            || self.set_live(k, v);
    }

    /// [wallpaper], начало: откуда и как часто брать обои, категории и расписание. true — ключ отсюда.
    fn set_wallpaper(&mut self, k: &str, v: &str) -> bool {
        match k {
            "source" => self.source = word(v),
            "interval_min" => self.interval_min = number(v, self.interval_min, 0, INTERVAL_MAX_MIN),
            "paused" => self.paused = flag(v, self.paused),
            // старый ключ из прошлых версий
            "per_monitor" => {
                if parse_bool(v) == Some(true) {
                    self.wall_mode = WallMode::PerMonitor;
                }
            }
            "wall_mode" => self.wall_mode = word(v),
            "folder" => self.folder = v.into(),
            "topics" => self.topics = topic_list(v),
            "schedule" => self.schedule = flag(v, self.schedule),
            "schedule_hours" => self.schedule_hours = v.replace(' ', ""),
            "topics_morning" => self.topics_slot[0] = topic_list(v),
            "topics_day" => self.topics_slot[1] = topic_list(v),
            "topics_evening" => self.topics_slot[2] = topic_list(v),
            "topics_night" => self.topics_slot[3] = topic_list(v),
            _ => return false,
        }
        true
    }

    /// [wallpaper], конец: поиск на Wallhaven, раскладка, кэш и анимация смены.
    fn set_search(&mut self, k: &str, v: &str) -> bool {
        match k {
            "query" => self.query = v.into(),
            "sorting" => self.sorting = word(v),
            "top_range" => self.top_range = v.into(),
            "categories" => self.categories = v.into(),
            "atleast" => self.atleast = v.into(),
            "ratios" => self.ratios = v.into(),
            "fit" => self.fit = word(v),
            "cache_keep" => self.cache_keep = number(v, self.cache_keep, 0, CACHE_KEEP_MAX),
            "favorites_mix" => self.favorites_mix = number(v, self.favorites_mix, 0, 100),
            "anim" => self.anim = word(v),
            "anim_ms" => self.anim_ms = number(v, self.anim_ms, 150, 5000),
            _ => return false,
        }
        true
    }

    /// [clock], начало: показывать ли часы, где и какими — стиль, шрифты, цвет, размер, место.
    fn set_clock_look(&mut self, k: &str, v: &str) -> bool {
        match k {
            "clock" => self.clock = flag(v, self.clock),
            "clock_monitor" => self.clock_monitor = word(v),
            "style" => self.style = word(v),
            "font" => self.font = v.into(),
            "font2" => self.font2 = v.into(),
            // непонятный цвет не меняет прежний
            "color" => self.color = parse_color(v).unwrap_or(self.color),
            "opacity" => self.opacity = number(v, self.opacity, 10, 100),
            "scale" => self.scale = number(v, self.scale, 30, 300),
            "position" => self.position = Position::from_loose_word(&v.to_lowercase()),
            "offset_x" => self.offset_x = signed(v, self.offset_x, -100, 100),
            "offset_y" => self.offset_y = signed(v, self.offset_y, -100, 100),
            _ => return false,
        }
        true
    }

    /// [clock], конец: секунды, мигание, язык и формат времени, тень и подложка.
    fn set_clock_details(&mut self, k: &str, v: &str) -> bool {
        match k {
            "seconds" => self.seconds = flag(v, self.seconds),
            "pixel_glow" => self.pixel_glow = flag(v, self.pixel_glow),
            "blink_colon" => self.blink_colon = flag(v, self.blink_colon),
            "lang" => self.lang = word(v),
            "time_format" => self.time_format = word(v),
            "shadow" => self.shadow = flag(v, self.shadow),
            "backdrop" => self.backdrop = word(v),
            "backdrop_opacity" => self.backdrop_opacity = number(v, self.backdrop_opacity, 10, 100),
            _ => return false,
        }
        true
    }

    /// [window]: окно настроек, проверка обновлений и горячие клавиши.
    fn set_window(&mut self, k: &str, v: &str) -> bool {
        match k {
            "ui_theme" => self.ui_theme = word(v),
            "ui_lang" => self.ui_lang = word(v),
            "update_check" => self.update_check = flag(v, self.update_check),
            "hotkeys" => self.hotkeys = flag(v, self.hotkeys),
            "hotkey_next" => self.hotkey_next = v.into(),
            "hotkey_fav" => self.hotkey_fav = v.into(),
            "hotkey_open" => self.hotkey_open = v.into(),
            "hotkey_ban" => self.hotkey_ban = v.into(),
            _ => return false,
        }
        true
    }

    /// [weather]: виджет погоды, город и его координаты.
    fn set_weather(&mut self, k: &str, v: &str) -> bool {
        // координата — только настоящее число в пределах карты; иначе остаётся прежняя
        let coord = |old: f64, max: f64| v.parse::<f64>().ok().filter(|x| x.is_finite() && x.abs() <= max).unwrap_or(old);
        match k {
            "weather" => self.weather = flag(v, self.weather),
            "weather_city" => self.weather_city = v.into(),
            "weather_lat" => self.weather_lat = coord(self.weather_lat, 90.0),
            "weather_lon" => self.weather_lon = coord(self.weather_lon, 180.0),
            "weather_position" => self.weather_position = Position::from_loose_word(&v.to_lowercase()),
            "weather_monitor" => self.weather_monitor = word(v),
            "weather_scale" => self.weather_scale = number(v, self.weather_scale, 30, 300),
            _ => return false,
        }
        true
    }

    /// [live]: живые обои — эффекты и видео.
    fn set_live(&mut self, k: &str, v: &str) -> bool {
        match k {
            "live" => self.live = word(v),
            "live_effect" => self.live_effect = word(v),
            "live_density" => self.live_density = number(v, self.live_density, 1, 3),
            "live_battery" => self.live_battery = flag(v, self.live_battery),
            "video_source" => self.video_source = word(v),
            "video_folder" => self.video_folder = v.into(),
            "video" => self.video = v.into(),
            "video_rotate" => self.video_rotate = flag(v, self.video_rotate),
            _ => return false,
        }
        true
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let tmp = path.with_extension("ini.tmp");
        std::fs::write(&tmp, self.to_ini().replace('\n', "\r\n"))?;
        std::fs::rename(&tmp, path)
    }

    /// Текст config.ini (переводы строк — простые «\n»; в файл они пишутся как принято в Windows).
    /// Собирается из кусков по разделам файла; каждый кусок — готовый текст с подсказками, в том же
    /// виде, в каком он лежит в файле. Текст закреплён эталоном (см. тесты, golden_*.ini).
    fn to_ini(&self) -> String {
        [
            "; Настройки Hora. Можно править прямо здесь — программа подхватит изменения сама.\n".to_string(),
            self.ini_wallpaper(),
            self.ini_search(),
            self.ini_clock_look(),
            self.ini_clock_details(),
            self.ini_window(),
            self.ini_weather(),
            self.ini_live(),
        ]
        .concat()
    }

    /// [wallpaper], начало: откуда и как часто брать обои, категории и расписание.
    fn ini_wallpaper(&self) -> String {
        let Config {
            source,
            interval_min,
            wall_mode,
            ..
        } = self;
        let (paused, schedule) = (b(self.paused), b(self.schedule));
        let (folder, topics, schedule_hours) = (
            Self::clean(&self.folder),
            Self::clean(&self.topics),
            Self::clean(&self.schedule_hours),
        );
        let [topics_morning, topics_day, topics_evening, topics_night] = self.topics_slot.each_ref().map(|t| Self::clean(t));
        format!(
            "
[wallpaper]
; откуда брать обои: wallhaven (интернет) | folder (своя папка) | both (то и другое) | favorites (только избранное)
source = {source}
; как часто менять, в минутах (0 = только вручную)
interval_min = {interval_min}
; 1 = автосмена на паузе
paused = {paused}
; обои на нескольких мониторах: same (одинаковые) | per_monitor (разные) | span (единые — одна картинка на все экраны)
wall_mode = {wall_mode}
; своя папка с картинками (пусто = папка wallpapers рядом с программой)
folder = {folder}
; категории (можно несколько через запятую, каждый раз берётся случайная из них):
;   nature mountains sea forest space city architecture abstract minimalism dark sunset
;   winter animals cars fantasy digital games anime ascii pixel cyberpunk synthwave lowpoly
;   flowers lake waterfall desert autumn aurora clouds planets japan cats macro
;   (пусто = свой запрос ниже или просто популярное)
topics = {topics}
; расписание: 1 = на каждое время суток свои категории (утро, день, вечер, ночь)
schedule = {schedule}
; когда начинаются утро, день, вечер и ночь (часы по порядку; 0 у ночи = полночь)
schedule_hours = {schedule_hours}
; категории для каждого времени суток (пусто = как основные topics выше)
topics_morning = {topics_morning}
topics_day = {topics_day}
topics_evening = {topics_evening}
topics_night = {topics_night}
"
        )
    }

    /// [wallpaper], конец: поиск на Wallhaven, раскладка, кэш и анимация смены.
    fn ini_search(&self) -> String {
        let Config {
            sorting,
            top_range,
            categories,
            atleast,
            ratios,
            fit,
            cache_keep,
            favorites_mix,
            anim,
            anim_ms,
            ..
        } = self;
        let query = Self::clean(&self.query);
        format!(
            "; свой запрос для Wallhaven (если категории не выбраны), например: nature mountains   или   abstract dark
query = {query}
; toplist = популярные за период | random = случайные
sorting = {sorting}
; период для toplist: 1d 3d 1w 1M 3M 6M 1y
top_range = {top_range}
; категории Wallhaven (general/anime/people): 100 = только общие
categories = {categories}
; минимальное разрешение (auto = как у монитора), например 2560x1440
atleast = {atleast}
; пропорции (auto = как у монитора), например 16x9 или 21x9
ratios = {ratios}
; как растягивать: fill | fit | stretch | center | tile | span
fit = {fit}
; сколько скачанных обоев хранить в кэше
cache_keep = {cache_keep}
; как часто показывать избранное (папка favorites) среди новых обоев, % (0 — никогда)
favorites_mix = {favorites_mix}
; анимация смены обоев: none | fade (растворение) | slide (сдвиг) | wipe (шторка) | circle (круг) | blinds (жалюзи) | random
anim = {anim}
; длительность анимации, мс
anim_ms = {anim_ms}
"
        )
    }

    /// [clock], начало: показывать ли часы, где и какими — стиль, шрифты, цвет, размер, место.
    fn ini_clock_look(&self) -> String {
        let Config {
            clock_monitor,
            style,
            opacity,
            scale,
            position,
            offset_x,
            offset_y,
            ..
        } = self;
        let clock = b(self.clock);
        let (font, font2) = (Self::clean(&self.font), Self::clean(&self.font2));
        let color = if self.color == COLOR_AUTO {
            "auto".to_string()
        } else {
            format!("{:06X}", self.color)
        };
        format!(
"
[clock]
; 1 = показывать часы на рабочем столе
clock = {clock}
; на каком мониторе часы: primary (основной) | second (второй) | all (на всех)
clock_monitor = {clock_monitor}
; стиль: hero (как на фото) | photo (точно как на фото — свой шрифт с разрывами) | minimal | split (время | дата) | vertical | words (словами)
;        calendar (большое число) | outline (контур) | poster | line (одной строкой) | techno | analog (стрелочные)
;        pixel (пиксельное табло) | block (блочный пиксель)
style = {style}
; шрифт крупного текста: auto | встроенные: Michroma, Unbounded, Jura, Russo One, Oswald, Comfortaa, Tektur,
;   Exo 2, Montserrat Alternates Light, Cormorant Garamond, Press Start 2P | или любой установленный (Bahnschrift, Georgia...)
; Michroma — только латиница, для русского берите любой другой
font = {font}
; шрифт мелкого текста (дата): auto | любое имя шрифта
font2 = {font2}
; цвет текста в HEX (например FFFFFF) или auto — белый/тёмный по яркости обоев
color = {color}
; непрозрачность, %
opacity = {opacity}
; размер, % (100 = обычный)
scale = {scale}
; положение: center | top | bottom | left | right | top-left | top-right | bottom-left | bottom-right
position = {position}
; сдвиг в процентах экрана (минус = влево/вверх)
offset_x = {offset_x}
offset_y = {offset_y}
"
        )
    }

    /// [clock], конец: секунды, мигание, язык и формат времени, тень и подложка.
    fn ini_clock_details(&self) -> String {
        let Config {
            lang,
            time_format,
            backdrop,
            backdrop_opacity,
            ..
        } = self;
        let (seconds, pixel_glow, blink_colon, shadow) = (b(self.seconds), b(self.pixel_glow), b(self.blink_colon), b(self.shadow));
        format!(
            "; 1 = показывать секунды (перерисовка раз в секунду)
seconds = {seconds}
; «Пиксельное табло»: 1 = мягкое свечение вокруг точек
pixel_glow = {pixel_glow}
; «Пиксельное табло» и «Блочный пиксель»: 1 = двоеточие мигает (часы перерисовываются раз в секунду)
blink_colon = {blink_colon}
; язык: ru | en
lang = {lang}
; формат времени: auto | 24 | 12
time_format = {time_format}
; 1 = мягкая тень под текстом (читается на светлых обоях)
shadow = {shadow}
; подложка «матовое стекло» под часами и погодой: off (нет) | on (всегда) | auto (только на пёстром фоне)
backdrop = {backdrop}
; непрозрачность подложки, % (100 — сплошная, 10 — почти невидимая)
backdrop_opacity = {backdrop_opacity}
"
        )
    }

    /// [window]: окно настроек, проверка обновлений и горячие клавиши.
    fn ini_window(&self) -> String {
        let Config { ui_theme, ui_lang, .. } = self;
        let (update_check, hotkeys) = (b(self.update_check), b(self.hotkeys));
        let [hotkey_next, hotkey_fav, hotkey_open, hotkey_ban] =
            [&self.hotkey_next, &self.hotkey_fav, &self.hotkey_open, &self.hotkey_ban].map(|k| Self::clean(k));
        format!(
            "
[window]
; тема окна настроек: auto (как в Windows) | light (светлая) | dark (тёмная)
ui_theme = {ui_theme}
; язык окна и меню: auto (как в Windows) | ru | en
ui_lang = {ui_lang}
; 1 = раз в день проверять на GitHub, нет ли новой версии (обновление ставится только с верной подписью)
update_check = {update_check}
; горячие клавиши: 1 = включены. Сочетание — через «+»: Win, Ctrl, Alt, Shift и клавиша (буква, цифра, F1–F12)
hotkeys = {hotkeys}
; следующие обои
hotkey_next = {hotkey_next}
; текущие обои — в избранное (повторно — убрать); на нескольких мониторах — того, где курсор мыши
hotkey_fav = {hotkey_fav}
; открыть окно настроек
hotkey_open = {hotkey_open}
; больше не показывать обои (на нескольких мониторах — того, где курсор мыши)
hotkey_ban = {hotkey_ban}
"
        )
    }

    /// [weather]: виджет погоды, город и его координаты.
    fn ini_weather(&self) -> String {
        let Config {
            weather_lat,
            weather_lon,
            weather_position,
            weather_monitor,
            weather_scale,
            ..
        } = self;
        let (weather, weather_city) = (b(self.weather), Self::clean(&self.weather_city));
        format!(
            "
[weather]
; 1 = показывать виджет погоды на рабочем столе (данные: open-meteo.com, без ключа)
weather = {weather}
; город и его координаты — проще всего выбрать в окне настроек, раздел «Погода»
weather_city = {weather_city}
weather_lat = {weather_lat}
weather_lon = {weather_lon}
; положение виджета: center | top | bottom | left | right | top-left | top-right | bottom-left | bottom-right
weather_position = {weather_position}
; на каком мониторе: primary | second | all
weather_monitor = {weather_monitor}
; размер виджета, %
weather_scale = {weather_scale}
"
        )
    }

    /// [live]: живые обои — эффекты и видео.
    fn ini_live(&self) -> String {
        let Config {
            live,
            live_effect,
            live_density,
            video_source,
            ..
        } = self;
        let (live_battery, video_rotate) = (b(self.live_battery), b(self.video_rotate));
        let (video_folder, video) = (Self::clean(&self.video_folder), Self::clean(&self.video));
        format!(
            "
[live]
; живые обои: off (выключены) | effects (эффекты поверх обоев) | video (видео вместо картинки)
live = {live}
; эффект: snow (снег) | rain (дождь) | stars (звёзды) | leaves (листопад) | fireflies (светлячки) | weather (по погоде)
live_effect = {live_effect}
; сколько частиц: 1 мало | 2 средне | 3 много
live_density = {live_density}
; 1 = замирать при работе от батареи
live_battery = {live_battery}
; откуда брать видео: both (всё) | folder (своя папка) | we (обои Wallpaper Engine типа «видео»)
video_source = {video_source}
; своя папка с видео (пусто = папка videos рядом с программой)
video_folder = {video_folder}
; текущее видео
video = {video}
; 1 = менять видео с тем же интервалом, что и обои
video_rotate = {video_rotate}
"
        )
    }

    /// Строки без управляющих символов — чтобы значение не «перетекло» на следующую строку файла.
    fn clean(s: &str) -> String {
        s.chars().filter(|c| !c.is_control()).collect()
    }

    /// Двоеточие сейчас мигает? Только в пиксельных стилях: они всегда рисуются своими шрифтами,
    /// а в них есть «пустое двоеточие» той же ширины — цифры не прыгают.
    pub fn blinking(&self) -> bool {
        self.blink_colon && self.style.is_pixel_font()
    }

    /// Перерисовывать часы раз в секунду (секунды на экране или мигающее двоеточие).
    pub fn every_second(&self) -> bool {
        self.seconds || self.blinking()
    }

    pub fn is_24h(&self) -> bool {
        match self.time_format {
            TimeFormat::H12 => false,
            TimeFormat::H24 => true,
            TimeFormat::Auto => self.lang != Lang::En,
        }
    }
}

#[cfg(test)]
mod tests;
