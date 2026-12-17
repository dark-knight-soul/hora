// Настройки: сохранение в config.ini, применение изменений и перечитывание файла, если его поправили руками.
use super::{local_hour, spawn_worker, App};
use crate::config::{Config, LiveMode};
use crate::msg::{kill_timer, set_timer, T_RECHANGE, T_RELOAD, T_TRIM, T_UPDATE};
use crate::util::log;
use crate::{i18n, wallpaper};
use std::path::PathBuf;

/// Когда файл меняли последний раз (None — файла нет или время недоступно).
fn mtime(p: &PathBuf) -> Option<std::time::SystemTime> {
    std::fs::metadata(p).ok()?.modified().ok()
}

/// Что надо перезапустить после изменения настроек.
#[derive(Debug, Default, PartialEq)]
struct Changes {
    /// Язык окна и меню.
    lang: bool,
    /// Режим обоев на мониторах — нужен свежий снимок «какие обои где».
    mon_walls: bool,
    /// Горячие клавиши — зарегистрировать заново.
    hotkeys: bool,
    /// Автопроверку обновлений включили (Some(true)) или выключили (Some(false)).
    update_check: Option<bool>,
    /// Период или пауза автосмены — таймер смены заново.
    schedule: bool,
    /// Способ растяжения обоев.
    fit: bool,
    /// Живые обои или источник видео — перечитать список видео.
    videos: bool,
    /// Поменялось то, от чего зависит выбор картинки, — подобрать обои заново.
    rechange: bool,
    /// Погоду включили/выключили или сменили город — загрузить заново.
    weather: bool,
    /// Сменились координаты города — прежнюю погоду больше не показывать.
    place: bool,
}

/// Сравнить новые настройки со старыми и решить, что перезапускать. `hour` — текущий час
/// (от него зависит, какие категории действуют по расписанию тем).
fn cfg_changes(c: &Config, old: &Config, hour: u32) -> Changes {
    let wall_keys = c.source != old.source
        || c.query != old.query
        || c.topics != old.topics
        || c.wall_mode != old.wall_mode
        || c.sorting != old.sorting
        || c.top_range != old.top_range
        || c.categories != old.categories
        || c.folder != old.folder;
    // расписание включили или поменяли темы текущего времени суток — сразу подходящие обои
    let topics_now = c.topics_at(hour) != old.topics_at(hour) && c.topics == old.topics;
    let place = c.weather_lat != old.weather_lat || c.weather_lon != old.weather_lon;
    Changes {
        lang: c.ui_lang != old.ui_lang,
        mon_walls: c.wall_mode != old.wall_mode,
        hotkeys: c.hotkeys != old.hotkeys
            || c.hotkey_next != old.hotkey_next
            || c.hotkey_fav != old.hotkey_fav
            || c.hotkey_open != old.hotkey_open
            || c.hotkey_ban != old.hotkey_ban,
        update_check: (c.update_check != old.update_check).then_some(c.update_check),
        schedule: c.interval_min != old.interval_min || c.paused != old.paused,
        fit: c.fit != old.fit,
        videos: c.live != old.live || c.video_source != old.video_source || c.video_folder != old.video_folder,
        // в режиме видео картинок не видно — подбирать их незачем
        rechange: (wall_keys || topics_now) && c.live != LiveMode::Video,
        weather: c.weather != old.weather || place || c.weather_city != old.weather_city,
        place,
    }
}

/// config.ini не прочитался (его как раз сохраняет блокнот, или он пуст). `fails` — сколько раз подряд
/// так уже было. Возвращает: (записать ли в журнал, пробовать ли ещё через секунду).
/// В журнал — только первый раз, повторов — не больше десяти: файл могли оставить пустым надолго.
fn reload_retry(fails: u32) -> (bool, bool) {
    (fails == 0, fails < 10)
}

impl App {
    pub(crate) fn save_cfg(&mut self) {
        if let Err(e) = self.cfg.save(&self.files.cfg_path) {
            log(&format!("не удалось сохранить настройки: {e}"));
        }
        self.remember_cfg_time();
    }

    /// Запомнить, когда config.ini меняли последний раз: по этому времени reload_if_changed отличает
    /// правку в блокноте от нашей собственной записи.
    pub(crate) fn remember_cfg_time(&mut self) {
        self.files.cfg_mtime = mtime(&self.files.cfg_path);
    }

    // ---- применение изменённых настроек ----
    /// Настройки поменялись (old — какими были): перезапустить то, что от них зависит.
    pub(crate) fn apply_cfg(&mut self, old: &Config) {
        let c = self.cfg.clone();
        let ch = cfg_changes(&c, old, local_hour());
        if ch.lang {
            i18n::set_lang(c.ui_lang); // окно и меню сразу на новом языке (окно перерисуется ниже)
        }
        if ch.mon_walls {
            self.refresh_mon_walls();
        }
        if ch.hotkeys {
            self.register_hotkeys();
        }
        match ch.update_check {
            Some(true) => set_timer(self.hwnd, T_UPDATE, 5_000),
            Some(false) => kill_timer(self.hwnd, T_UPDATE),
            None => {}
        }
        if ch.schedule {
            self.schedule_wallpaper();
        }
        if ch.fit {
            let fit = c.fit;
            // в фоне: вызов к Explorer может зависнуть вместе с ним
            if !spawn_worker(move || wallpaper::set_fit(fit)) {
                log("не удалось запустить поток, чтобы сменить способ растяжения обоев");
            }
        }
        if ch.videos {
            self.refresh_videos(true);
        }
        if ch.rechange {
            let _ = std::fs::create_dir_all(self.folder());
            // щёлкают категории подряд — подбираем, когда щёлкать перестали (1,2 с тишины)
            set_timer(self.hwnd, T_RECHANGE, 1200);
        }
        if ch.weather {
            if ch.place {
                self.forget_weather(); // старый город больше не показываем
            }
            self.start_weather();
        }
        self.tick_clock();
        // новые шрифты, стиль или размер часов — тяжёлая перерисовка; память вернём системе чуть позже
        set_timer(self.hwnd, T_TRIM, 3000);
    }

    /// config.ini изменился на диске (его правили в блокноте) — перечитать и применить.
    pub(crate) fn reload_if_changed(&mut self) {
        let m = mtime(&self.files.cfg_path);
        if m.is_none() || m == self.files.cfg_mtime {
            return;
        }
        static FAILS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let Some(new) = Config::try_load(&self.files.cfg_path) else {
            let (say, again) = reload_retry(FAILS.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            if say {
                log("config.ini сейчас не читается (занят или пуст) — оставляю прежние настройки");
            }
            if again {
                set_timer(self.hwnd, T_RELOAD, 1000);
            }
            return;
        };
        FAILS.store(0, std::sync::atomic::Ordering::Relaxed);
        self.files.cfg_mtime = m;
        let old = self.cfg.clone();
        self.cfg = new;
        if self.cfg != old {
            log("настройки перечитаны из файла");
            self.apply_cfg(&old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Sorting, Source, UiLang, VideoSource, WallFit, WallMode};

    /// Первый вариант перечисления, не равный данному (чтобы тест не зависел от имён вариантов).
    fn other<T: Copy + PartialEq>(all: &[T], now: T) -> T {
        *all.iter().find(|v| **v != now).expect("у перечисления один вариант")
    }

    /// Настройки по умолчанию с одной правкой.
    fn with(edit: impl FnOnce(&mut Config)) -> Config {
        let mut c = Config::default();
        edit(&mut c);
        c
    }

    fn changes(edit: impl FnOnce(&mut Config)) -> Changes {
        cfg_changes(&with(edit), &Config::default(), 12)
    }

    #[test]
    fn nothing_changed_nothing_restarts() {
        assert_eq!(changes(|_| {}), Changes::default());
        // настройки вида часов сюда не относятся: часы и так перерисовываются после любой правки
        assert_eq!(changes(|c| c.scale += 10), Changes::default());
        assert_eq!(changes(|c| c.seconds = !c.seconds), Changes::default());
    }

    #[test]
    fn each_setting_restarts_only_its_part() {
        let d = Config::default();
        assert_eq!(
            changes(|c| c.ui_lang = other(UiLang::ALL, d.ui_lang)),
            Changes {
                lang: true,
                ..Changes::default()
            }
        );
        assert_eq!(
            changes(|c| c.fit = other(WallFit::ALL, d.fit)),
            Changes {
                fit: true,
                ..Changes::default()
            }
        );
        for edit in [(|c: &mut Config| c.interval_min += 5) as fn(&mut Config), |c| c.paused = !c.paused] {
            assert_eq!(
                changes(edit),
                Changes {
                    schedule: true,
                    ..Changes::default()
                }
            );
        }
        for edit in [
            (|c: &mut Config| c.hotkeys = !c.hotkeys) as fn(&mut Config),
            |c| c.hotkey_next = "Ctrl+Alt+F1".into(),
            |c| c.hotkey_fav = "Ctrl+Alt+F2".into(),
            |c| c.hotkey_open = "Ctrl+Alt+F3".into(),
            |c| c.hotkey_ban = "Ctrl+Alt+F4".into(),
        ] {
            assert_eq!(
                changes(edit),
                Changes {
                    hotkeys: true,
                    ..Changes::default()
                }
            );
        }
    }

    #[test]
    fn update_check_switch_says_which_way() {
        let d = Config::default();
        assert_eq!(changes(|c| c.update_check = !d.update_check).update_check, Some(!d.update_check));
        let on = with(|c| c.update_check = true);
        let off = with(|c| c.update_check = false);
        assert_eq!(cfg_changes(&on, &off, 12).update_check, Some(true), "включили — проверить вскоре");
        assert_eq!(
            cfg_changes(&off, &on, 12).update_check,
            Some(false),
            "выключили — остановить таймер"
        );
        assert_eq!(cfg_changes(&on, &on, 12).update_check, None);
    }

    #[test]
    fn wallpaper_settings_ask_for_new_wallpaper() {
        let d = Config::default();
        for edit in [
            (|c: &mut Config| c.source = other(Source::ALL, c.source)) as fn(&mut Config),
            |c| c.query = "sunrise".into(),
            |c| c.topics = "space".into(),
            |c| c.sorting = other(Sorting::ALL, c.sorting),
            |c| c.top_range = "3d".into(),
            |c| c.categories = "010".into(),
            |c| c.folder = "D:\\обои".into(),
        ] {
            let ch = changes(edit);
            assert!(ch.rechange, "после этой правки обои надо подобрать заново");
            assert!(!ch.mon_walls && !ch.videos && !ch.weather);
        }
        // режим мониторов — и новые обои, и свежий снимок «какие обои где»
        let ch = changes(|c| c.wall_mode = other(WallMode::ALL, d.wall_mode));
        assert!(ch.rechange && ch.mon_walls);
    }

    #[test]
    fn in_video_mode_pictures_are_not_picked() {
        // включили видео и заодно сменили категории — картинок не видно, подбирать их незачем
        let ch = changes(|c| {
            c.live = LiveMode::Video;
            c.topics = "space".into();
        });
        assert!(!ch.rechange);
        assert!(ch.videos, "список видео при этом перечитываем");
        // источник или папка видео — тоже перечитать список
        assert!(changes(|c| c.video_source = other(VideoSource::ALL, c.video_source)).videos);
        assert!(changes(|c| c.video_folder = "D:\\видео".into()).videos);
    }

    #[test]
    fn schedule_topics_matter_only_for_current_time_of_day() {
        // расписание тем включено; час 12 — это «день» (второе время суток), час 2 — «ночь» (четвёртое)
        let base = with(|c| {
            c.schedule = true;
            c.schedule_hours = "6,12,18,23".into();
            c.topics = "nature".into();
            // своих категорий у времён суток нет — действуют общие
            c.topics_slot = Default::default();
        });
        let mut day = base.clone();
        day.topics_slot[1] = "space".into();
        assert!(cfg_changes(&day, &base, 12).rechange, "поменяли темы текущего времени суток");
        assert!(
            !cfg_changes(&day, &base, 2).rechange,
            "поменяли темы другого времени суток — обои не трогаем"
        );
        // само расписание включили, и у текущего времени суток свои темы — подбираем
        let mut off = day.clone();
        off.schedule = false;
        assert!(cfg_changes(&day, &off, 12).rechange);
        assert!(!cfg_changes(&day, &off, 2).rechange);
    }

    #[test]
    fn weather_reloads_and_forgets_old_city() {
        let on = changes(|c| c.weather = !c.weather);
        assert!(on.weather && !on.place);
        let name = changes(|c| c.weather_city = "Самарканд".into());
        assert!(name.weather && !name.place);
        // сменились координаты — прежняя погода относится к другому месту
        let moved = changes(|c| c.weather_lat += 1.0);
        assert!(moved.weather && moved.place);
        let moved = changes(|c| c.weather_lon -= 1.0);
        assert!(moved.weather && moved.place);
    }

    #[test]
    fn unreadable_config_is_retried_ten_times_and_logged_once() {
        assert_eq!(reload_retry(0), (true, true));
        assert_eq!(reload_retry(1), (false, true));
        assert_eq!(reload_retry(9), (false, true));
        assert_eq!(reload_retry(10), (false, false));
        assert_eq!(reload_retry(u32::MAX), (false, false));
    }

    #[test]
    fn mtime_of_missing_file_is_none() {
        let dir = std::env::temp_dir().join(format!("hora-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(mtime(&dir.join("нет.ini")), None);
        let f = dir.join("config.ini");
        std::fs::write(&f, "x").unwrap();
        assert!(mtime(&f).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
