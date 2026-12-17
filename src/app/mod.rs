// Состояние программы (App) и доступ к нему.
//
// Состояние разложено по частям, у каждой свой файл-владелец: в нём лежат и поля этой части, и всё,
// что с ними делают. Остальная программа (меню, окно настроек, главное окно) полей не видит вовсе —
// только методы App; исключения названы прямо у полей.
//   walls.rs     — смена обоев и какие обои на каком мониторе;
//   backdrop.rs  — фон под часами (копия обоев под экран);
//   favorites.rs — избранное и чёрный список;
//   forecast.rs  — погода;
//   video.rs     — живые обои (эффекты и видео);
//   updates.rs   — обновления;
//   settings.rs  — сохранение и применение настроек;
//   status.rs    — строка состояния;
//   hotkeys.rs, autostart.rs, tray.rs — горячие клавиши, автозапуск, значок в трее.
mod autostart;
mod backdrop;
mod favorites;
mod forecast;
mod hotkeys;
mod job;
mod settings;
mod status;
mod tray;
mod updates;
mod video;
mod walls;

pub(crate) use autostart::{autostart_enabled, migrate_autostart, set_autostart, APP_NAME, RUN_KEY};
pub(crate) use favorites::{ban_on_monitor, ban_wallpapers, blacklist_path, fav_toggle, favorites_dir, unban_last};
pub(crate) use forecast::WeatherParcel;
pub(crate) use hotkeys::Hotkey;
pub(crate) use tray::{tray_icon, CRASH_BALLOON};
pub(crate) use updates::{CheckResult, DownloadResult, UpdateView};
pub(crate) use walls::MonWalls;

use crate::config::Config;
use crate::msg::{kill_timer, set_timer, T_CLOCK};
use crate::util::log;
use crate::{clock, config, ui, util, wallpaper, winproc};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{HINSTANCE, HWND};

/// Всё, что программа помнит во время работы. Живёт в главном потоке; доступ — через `with_app`.
pub(crate) struct App {
    /// Главное (невидимое) окно: ему приходят таймеры и ответы фоновых потоков.
    hwnd: HWND,
    /// Настройки. Открыты всей программе: их читают и правят меню, окно настроек и почти каждая часть
    /// состояния. Поменял — вызови save_cfg и apply_cfg (так делает menu::on_menu).
    pub(crate) cfg: Config,
    /// Окна часов на рабочем столе. Открыты: у часов свой набор методов (clock::Clock), а что внутри — закрыто там.
    pub(crate) clock: clock::Clock,
    /// Где лежат настройки, состояние и кэш.
    files: Files,
    /// Последняя строка состояния (в меню и в окне).
    status: status::Status,
    /// Горячие клавиши зарегистрированы (в порядке Hotkey::ALL).
    hotkeys_ok: [bool; 4],
    /// Смена обоев.
    walls: walls::Walls,
    /// Фон под часами.
    bg: backdrop::BgState,
    /// Избранное и чёрный список.
    lists: favorites::Lists,
    /// Погода.
    weather: forecast::Forecast,
    /// Живые обои.
    live: video::LiveState,
    /// Обновления.
    updates: updates::Updates,
    /// Минута суток, с которой окно настроек обновляли в последний раз (см. clock_timer).
    window_minute: Option<u32>,
}

/// Файлы программы.
struct Files {
    /// config.ini.
    cfg_path: PathBuf,
    /// Когда config.ini меняли в последний раз — чтобы заметить правку в блокноте.
    cfg_mtime: Option<std::time::SystemTime>,
    /// state.txt: когда меняли обои и какие стоят.
    state_path: PathBuf,
    /// Папка кэша: скачанные картинки и фон под часами.
    cache: PathBuf,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Выполнить действие с состоянием программы (если оно сейчас не занято).
pub(crate) fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| match a.try_borrow_mut() {
        Ok(mut g) => g.as_mut().map(f),
        Err(_) => None,
    })
}

/// Отдать готовое состояние на хранение — с этого момента оно доступно через `with_app`.
pub(crate) fn install_app(app: App) {
    APP.with(|a| *a.borrow_mut() = Some(app));
}

/// Местное время сейчас.
fn local_time() -> clock::SysTime {
    // SAFETY: SYSTEMTIME состоит из одних чисел — нулевое заполнение для неё допустимо.
    let mut st: clock::SysTime = unsafe { std::mem::zeroed() };
    // SAFETY: GetLocalTime только заполняет переданную структуру; указатель на неё действителен весь вызов.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st) };
    st
}

/// Текущий час (0..23) по местному времени.
fn local_hour() -> u32 {
    local_time().wHour as u32
}

/// Текущая минута суток (0..1439) по местному времени.
fn local_minute() -> u32 {
    let st = local_time();
    st.wHour as u32 * 60 + st.wMinute as u32
}

/// Пора ли обновить окно настроек по тику часов. От времени в окне зависит только предпросмотр
/// часов, а он пересобирается раз в минуту (ui::preview) — значит, и обновлять окно чаще незачем.
/// `shown` — минута прошлого обновления (None — ещё не обновляли), `now` — минута сейчас.
fn window_needs_refresh(shown: Option<u32>, now: u32) -> bool {
    shown != Some(now)
}

/// Запустить работу в фоновом потоке с маленьким стеком (256 КБ хватает, а память программа бережёт).
/// false — поток создать не удалось, работа не начата.
fn spawn_worker(work: impl FnOnce() + Send + 'static) -> bool {
    std::thread::Builder::new().stack_size(256 * 1024).spawn(work).is_ok()
}

/// Разобрать state.txt: когда последний раз меняли обои (последняя строка `last=`) и какие файлы
/// стояли (строки `current=`, как записаны — есть ли такие файлы, проверяет уже load_state).
fn parse_state(text: &str) -> (Option<u64>, Vec<&str>) {
    let (mut last, mut current) = (None, Vec::new());
    for l in text.lines() {
        if let Some(v) = l.strip_prefix("last=") {
            last = Some(v.trim().parse().unwrap_or(0));
        } else if let Some(v) = l.strip_prefix("current=") {
            if !v.trim().is_empty() {
                current.push(v.trim());
            }
        }
    }
    (last, current)
}

/// Текст state.txt — то, что потом читает parse_state.
fn state_text(last_change: u64, current: &[PathBuf]) -> String {
    let mut s = format!("last={last_change}\n");
    for p in current {
        s += &format!("current={}\n", p.display());
    }
    s
}

/// Записать state.txt целиком — через временный файл (см. wallpaper::write_atomic).
fn write_state(path: &Path, text: &str) -> std::io::Result<()> {
    wallpaper::write_atomic(path, text.as_bytes())
}

/// Время последней смены обоев из файла, но не позже «сейчас».
fn sane_last(last: u64, now: u64) -> u64 {
    last.min(now)
}

impl App {
    /// Состояние только что запущенной программы: hwnd — главное (невидимое) окно, hinst — модуль
    /// программы (нужен окнам часов), cache — папка кэша.
    pub(crate) fn new(hwnd: HWND, hinst: HINSTANCE, cfg: Config, cfg_path: PathBuf, cache: PathBuf) -> App {
        App {
            hwnd,
            cfg,
            clock: clock::Clock::new(hinst, cache.clone()),
            files: Files {
                cfg_path,
                cfg_mtime: None,
                state_path: cache.join("state.txt"),
                cache,
            },
            status: status::Status::default(),
            hotkeys_ok: [false; 4],
            walls: walls::Walls::new(local_hour()),
            bg: backdrop::BgState::default(),
            lists: favorites::Lists::default(),
            weather: forecast::Forecast::default(),
            live: video::LiveState::new(hwnd),
            updates: updates::Updates::default(),
            window_minute: None,
        }
    }

    /// Главное окно программы.
    pub(crate) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// Папка кэша.
    pub(crate) fn cache(&self) -> &Path {
        &self.files.cache
    }

    /// Путь к config.ini.
    pub(crate) fn cfg_path(&self) -> &Path {
        &self.files.cfg_path
    }

    /// Последняя строка состояния: что программа сделала последним.
    pub(crate) fn status(&self) -> &status::Status {
        &self.status
    }

    /// Папка пользователя с его обоями.
    pub(crate) fn folder(&self) -> PathBuf {
        if self.cfg.folder.trim().is_empty() {
            util::app_dir().join("wallpapers")
        } else {
            PathBuf::from(self.cfg.folder.trim())
        }
    }

    /// Записать state.txt: когда меняли обои и какие стоят. Через временный файл и переименование —
    /// сбой посреди записи не оставит от файла обрубок (а с ним — автосмену «с нуля» после запуска).
    pub(crate) fn save_state(&self) {
        let text = state_text(self.walls.last_change, &self.walls.current);
        if let Err(e) = write_state(&self.files.state_path, &text) {
            log(&format!("не удалось записать {}: {e}", self.files.state_path.display()));
        }
    }

    pub(crate) fn load_state(&mut self) {
        if let Ok(t) = std::fs::read_to_string(&self.files.state_path) {
            let (last, current) = parse_state(&t);
            if let Some(last) = last {
                // Время из файла не может быть позже «сейчас»: если часы компьютера раньше спешили
                // (или файл правили руками), автосмена ждала бы, пока настоящее время его догонит.
                self.walls.last_change = sane_last(last, util::now_unix());
            }
            // файл обоев с прошлого раза могли удалить — такие не берём
            self.walls
                .current
                .extend(current.into_iter().map(PathBuf::from).filter(|p| p.exists()));
        }
    }

    // ---- часы ----
    /// Перерисовать часы после события (сменили настройку, пришла погода, готов фон, проснулся компьютер)
    /// и обновить окно настроек: событие могло изменить то, что оно показывает.
    pub(crate) fn tick_clock(&mut self) {
        self.redraw_clock();
        self.window_minute = Some(local_minute());
        ui::refresh();
    }

    /// T_CLOCK: очередной тик часов. Окно настроек обновляем, только когда сменилась минута: с секундами
    /// на часах тик идёт каждую секунду, и раньше открытое окно перерисовывалось целиком каждую секунду,
    /// хотя ничего в нём не менялось.
    pub(crate) fn clock_timer(&mut self) {
        self.redraw_clock();
        let now = local_minute();
        if window_needs_refresh(self.window_minute, now) {
            self.window_minute = Some(now);
            ui::refresh();
        }
    }

    /// Перерисовать часы и назначить следующую перерисовку; заодно сверить живые обои и слежку за столом.
    fn redraw_clock(&mut self) {
        kill_timer(self.hwnd, T_CLOCK);
        // живые обои идут на всех мониторах — тогда и окна часов нужны на каждом
        self.clock.all_monitors = self.refresh_live_mode();
        let cfg = self.clock_cfg();
        self.clock.render(&cfg, self.weather.now());
        self.sync_live();
        winproc::watch_desktop(self.clock.host_window());
        set_timer(self.hwnd, T_CLOCK, clock::ms_to_next_tick(&self.cfg));
        // Память здесь системе не возвращаем: тик идёт каждую минуту, и каждый раз после сброса
        // те же страницы пришлось бы поднимать с диска заново. Её возвращает таймер T_TRIM —
        // его заводят после тяжёлой работы (смена обоев, сборка фона, закрытие окна настроек).
    }

    /// Настройки для часов. Поверх видео нельзя заранее узнать яркость фона и размыть его под
    /// подложкой, поэтому там «авто»-цвет — белый с тёмным ореолом, а подложка выключена.
    pub(crate) fn clock_cfg(&self) -> Config {
        let mut c = self.cfg.clone();
        if self.shows_video() {
            if c.color == config::COLOR_AUTO {
                c.color = 0xFFFFFF;
                c.halo = true;
                c.shadow = true;
            }
            c.backdrop = config::Backdrop::Off;
        }
        c
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_state, sane_last, state_text, window_needs_refresh, write_state};
    use std::path::PathBuf;

    // что записали, то и прочитали
    #[test]
    fn state_text_round_trip() {
        let current = [PathBuf::from("C:\\cache\\a.jpg"), PathBuf::from("D:\\мои обои\\b 1.png")];
        let text = state_text(1_700_000_000, &current);
        assert_eq!(text, "last=1700000000\ncurrent=C:\\cache\\a.jpg\ncurrent=D:\\мои обои\\b 1.png\n");
        let (last, read) = parse_state(&text);
        assert_eq!(last, Some(1_700_000_000));
        assert_eq!(read, ["C:\\cache\\a.jpg", "D:\\мои обои\\b 1.png"]);
        // обоев ещё не ставили — только время
        assert_eq!(state_text(0, &[]), "last=0\n");
    }

    // state.txt заменяется целиком и без «хвостов»: временного файла рядом не остаётся
    #[test]
    fn state_file_is_replaced_whole() {
        let dir = std::env::temp_dir().join(format!("hora-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.txt");
        write_state(
            &path,
            &state_text(1, &[PathBuf::from("C:\\cache\\очень-длинное-имя-прежней-картинки.jpg")]),
        )
        .unwrap();
        write_state(&path, &state_text(2, &[])).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "last=2\n");
        let left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left, [std::ffi::OsString::from("state.txt")], "рядом остался временный файл");
        // папки нет — это ошибка (её пишут в журнал), а не тихий пропуск
        assert!(write_state(&dir.join("нет-такой-папки").join("state.txt"), "last=3\n").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Текст функции из этого файла: от её заголовка до конца тела (по отступу закрывающей скобки).
    fn body_of<'a>(source: &'a str, header: &str) -> &'a str {
        let from = source.find(header).unwrap_or_else(|| panic!("не нашлась функция {header}"));
        let len = source[from..].find("\n    }\n").expect("у функции нет конца");
        &source[from..from + len]
    }

    // Раньше каждая перерисовка часов (раз в минуту) возвращала память системе — тысячи лишних
    // подкачек страниц в день. Теперь это делает только таймер T_TRIM после тяжёлой работы.
    #[test]
    fn clock_tick_does_not_trim_memory() {
        let src = include_str!("mod.rs");
        let redraw = body_of(src, "fn redraw_clock(&mut self)");
        assert!(redraw.contains("clock.render"), "нашлась не та функция");
        // и сама перерисовка, и оба её входа: после события и по таймеру
        for body in [
            redraw,
            body_of(src, "pub(crate) fn tick_clock(&mut self)"),
            body_of(src, "pub(crate) fn clock_timer(&mut self)"),
        ] {
            assert!(
                body.contains("redraw_clock") && !body.contains("trim_memory("),
                "тик часов снова возвращает память системе"
            );
        }
    }

    // С секундами на часах тик идёт каждую секунду. Окно настроек при этом обновляется раз в минуту:
    // от времени в нём зависит только предпросмотр часов, а он пересобирается по смене минуты.
    #[test]
    fn settings_window_is_refreshed_once_a_minute() {
        // окно ещё не обновляли — обновляем
        assert!(window_needs_refresh(None, 0));
        // 12:34:00 … 12:34:59 — та же минута: шестьдесят тиков, ни одного обновления
        let shown = Some(12 * 60 + 34);
        assert!(!window_needs_refresh(shown, 12 * 60 + 34));
        // 12:35 — минута сменилась, предпросмотр устарел
        assert!(window_needs_refresh(shown, 12 * 60 + 35));
        // полночь и перевод часов назад — тоже «другая минута»
        assert!(window_needs_refresh(Some(23 * 60 + 59), 0));
        assert!(window_needs_refresh(shown, 11 * 60 + 34));
    }

    // Таймер часов идёт через clock_timer (обновляет окно по смене минуты), а не через tick_clock
    // (обновляет всегда): иначе окно снова перерисовывалось бы каждую секунду.
    #[test]
    fn clock_timer_uses_the_quiet_path() {
        let timers = include_str!("../winproc/timers.rs");
        let at = timers.find("T_CLOCK => {").expect("в timers.rs нет ветки T_CLOCK");
        let arm = &timers[at..at + timers[at..].find('}').unwrap()];
        assert!(arm.contains("a.clock_timer()") && !arm.contains("tick_clock"), "{arm}");
    }

    #[test]
    fn last_change_is_never_in_the_future() {
        assert_eq!(sane_last(1_700_000_000, 1_800_000_000), 1_700_000_000, "прошлое не трогаем");
        assert_eq!(sane_last(1_800_000_000, 1_800_000_000), 1_800_000_000);
        // часы компьютера спешили на год: без поправки автосмена ждала бы целый год
        assert_eq!(sane_last(1_800_000_000 + 365 * 86_400, 1_800_000_000), 1_800_000_000);
        assert_eq!(sane_last(u64::MAX, 0), 0);
    }

    #[test]
    fn state_file() {
        let (last, current) = parse_state("last=1700000000\ncurrent=C:\\cache\\a.jpg\ncurrent=C:\\cache\\b.png\n");
        assert_eq!(last, Some(1_700_000_000));
        assert_eq!(current, ["C:\\cache\\a.jpg", "C:\\cache\\b.png"]);
    }

    // пустой, битый и чужой текст программу не ломают
    #[test]
    fn state_file_garbage() {
        assert_eq!(parse_state(""), (None, vec![]));
        assert_eq!(parse_state("что-то другое\nlast\n=5"), (None, vec![]));
        // время не число — считаем, что обои не меняли никогда; пустые пути пропускаем; пробелы по краям не важны
        let (last, current) = parse_state("last=вчера\r\ncurrent=\r\ncurrent=   \r\ncurrent= D:\\w 1.jpg \r\n");
        assert_eq!(last, Some(0));
        assert_eq!(current, ["D:\\w 1.jpg"]);
        // строк last несколько — действует последняя
        assert_eq!(parse_state("last=1\nlast=2").0, Some(2));
    }
}
