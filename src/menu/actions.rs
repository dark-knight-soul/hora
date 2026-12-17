// Что делать, когда выбран пункт меню (или нажата кнопка в окне настроек — команды те же).
use super::ids::{sched_parts, Command, SchedPick};
use super::labels::{ANIMS, ANIM_SPEEDS, BACKDROPS, CLOCK_MONS, COLORS, FAV_MIXES, FONTS, FONTS2, INTERVALS, LANGS, LIVE_DENSITY};
use super::labels::{
    LIVE_EFFECTS, LIVE_MODES, OPACITIES, POSITIONS, SCALES, SOURCES, STYLES, UI_LANGS, UI_THEMES, VIDEO_SOURCES, WALL_MODES,
};
use crate::app::App;
use crate::app::{ban_on_monitor, ban_wallpapers, blacklist_path, fav_toggle, favorites_dir, unban_last};
use crate::autostart::{autostart_enabled, set_autostart};
use crate::config::{LiveMode, Position, Source, TimeFormat};
use crate::i18n::tr;
use crate::{crash, util, wallpaper};
use std::path::PathBuf;

/// Что сделать после выбора пункта меню, когда состояние уже отпущено (открыть файл/папку).
pub(crate) enum After {
    Nothing,
    Open(PathBuf),
    Settings,
    Quit,
}

/// Чем закончилась команда.
enum Step {
    /// команда поменяла настройки (или собиралась) — их надо сохранить и применить
    Cfg,
    /// команда выполнена целиком, настройки сохранять не нужно
    Done(After),
}

/// Команда выполнена целиком, после неё делать нечего.
const DONE: Step = Step::Done(After::Nothing);

/// Выполнить команду меню: если она поменяла настройки — сохранить их и применить.
pub(crate) fn on_menu(a: &mut App, cmd: Command) -> After {
    let old = a.cfg.clone();
    if let Step::Done(after) = run(a, cmd) {
        return after;
    }
    if a.cfg != old {
        a.save_cfg();
        a.apply_cfg(&old);
    }
    After::Nothing
}

/// Отметить / снять значение в списке через запятую («nature,space»): есть — убираем, нет — добавляем в конец.
fn toggle_in_list(list: &str, item: &str) -> String {
    let mut list: Vec<String> = list.split(',').filter(|s| !s.is_empty()).map(|s| s.to_string()).collect();
    if let Some(i) = list.iter().position(|s| s == item) {
        list.remove(i);
    } else {
        list.push(item.to_string());
    }
    list.join(",")
}

/// Что делает каждая команда. Перебраны все до одной, без «остальных»: появится новая команда —
/// компилятор не даст забыть про неё здесь. Команда, которая только правит настройки, просто меняет
/// `a.cfg` (сохранит и применит их on_menu); остальные выходят сами — через `return`.
fn run(a: &mut App, cmd: Command) -> Step {
    match cmd {
        // ---- смена обоев ----
        Command::Next => {
            a.start_change();
            return DONE;
        }
        Command::Pause => a.cfg.paused = !a.cfg.paused,
        Command::Save => {
            a.save_current_to_folder();
            return DONE;
        }
        Command::WallMode(i) => a.cfg.wall_mode = WALL_MODES[i].0,
        Command::Anim(i) => a.cfg.anim = ANIMS[i].0,
        Command::AnimSpeed(i) => a.cfg.anim_ms = ANIM_SPEEDS[i].0,
        Command::Interval(i) => {
            a.cfg.interval_min = INTERVALS[i].0;
            // отсчёт нового интервала — с текущего момента
            a.restart_interval();
        }
        Command::Source(i) => a.cfg.source = SOURCES[i].0,
        Command::Folder => {
            let f = a.folder();
            let _ = std::fs::create_dir_all(&f);
            return Step::Done(After::Open(f));
        }

        // ---- избранное и чёрный список ----
        Command::Fav => {
            let t = a.current().to_vec();
            fav_toggle(a, t);
            return DONE;
        }
        Command::FavMon(i) => {
            let t = a.targets_on(i);
            fav_toggle(a, t);
            return DONE;
        }
        Command::Ban => {
            let t = a.current().to_vec();
            ban_wallpapers(a, t, None);
            return DONE;
        }
        Command::BanMon(i) => {
            ban_on_monitor(a, i);
            return DONE;
        }
        Command::BanUndo => {
            unban_last(a);
            return DONE;
        }
        Command::FavDir => {
            let dir = favorites_dir();
            let _ = std::fs::create_dir_all(&dir);
            return Step::Done(After::Open(dir));
        }
        Command::BanOpen => {
            let path = blacklist_path();
            if !path.exists() {
                let _ = wallpaper::save_blacklist(&path, &[]);
            }
            return Step::Done(After::Open(path));
        }
        Command::FavMix(i) => a.cfg.favorites_mix = FAV_MIXES[i].0,

        // ---- живые обои ----
        Command::Live(i) => a.cfg.live = LIVE_MODES[i].0,
        Command::LiveEffect(i) => {
            // выбор эффекта из меню трея сразу включает эффекты
            a.cfg.live_effect = LIVE_EFFECTS[i].0;
            a.cfg.live = LiveMode::Effects;
        }
        Command::LiveDensity(i) => a.cfg.live_density = LIVE_DENSITY[i].0,
        Command::LiveBattery => a.cfg.live_battery = !a.cfg.live_battery,
        Command::VideoSource(i) => a.cfg.video_source = VIDEO_SOURCES[i].0,
        Command::VideoRotate => a.cfg.video_rotate = !a.cfg.video_rotate,
        Command::VideoDir => {
            let dir = a.video_folder();
            let _ = std::fs::create_dir_all(&dir);
            return Step::Done(After::Open(dir));
        }
        Command::VideoNext => {
            a.cfg.live = LiveMode::Video;
            a.next_video();
            a.tick_clock();
            return DONE;
        }
        Command::VideoPick(i) => return pick_video(a, i),

        // ---- категории и расписание тем ----
        Command::SchedOn => a.cfg.schedule = !a.cfg.schedule,
        Command::Sched(data) => match sched_parts(data) {
            (slot, Some(SchedPick::Same)) => a.cfg.topics_slot[slot].clear(),
            // отметить / снять категорию у этого времени суток
            (slot, Some(SchedPick::Topic(i))) => {
                a.cfg.topics_slot[slot] = toggle_in_list(&a.cfg.topics_slot[slot], wallpaper::TOPICS[i].id());
            }
            (_, None) => {}
        },
        Command::TopicAny => {
            a.cfg.topics.clear();
            a.cfg.query.clear();
        }
        Command::Topic(i) => {
            // отметить / снять категорию
            a.cfg.topics = toggle_in_list(&a.cfg.topics, wallpaper::TOPICS[i].id());
            // категории — для интернета; если сейчас стоит «Моя папка», переключаем на Wallhaven
            if a.cfg.source == Source::Folder {
                a.cfg.source = Source::Wallhaven;
            }
        }

        // ---- часы ----
        Command::ClockOn => a.cfg.clock = !a.cfg.clock,
        Command::ClockMon(i) => a.cfg.clock_monitor = CLOCK_MONS[i].0,
        Command::Style(i) => a.cfg.style = STYLES[i].0,
        Command::Seconds => a.cfg.seconds = !a.cfg.seconds,
        Command::H24 => a.cfg.time_format = if a.cfg.is_24h() { TimeFormat::H12 } else { TimeFormat::H24 },
        Command::Shadow => a.cfg.shadow = !a.cfg.shadow,
        Command::Glow => a.cfg.pixel_glow = !a.cfg.pixel_glow,
        Command::Blink => a.cfg.blink_colon = !a.cfg.blink_colon,
        Command::Lang(i) => {
            a.cfg.lang = LANGS[i].0;
            a.cfg.time_format = TimeFormat::Auto;
        }
        Command::Pos(i) => {
            a.cfg.position = POSITIONS[i].0;
            a.cfg.offset_x = 0;
            a.cfg.offset_y = if a.cfg.position == Position::Center { -4 } else { 0 };
        }
        Command::Scale(i) => a.cfg.scale = SCALES[i],
        Command::Color(i) => a.cfg.color = COLORS[i].0,
        Command::Opacity(i) => a.cfg.opacity = OPACITIES[i],
        Command::Font(i) => {
            // пустое имя в списке шрифтов — разделитель, такая команда ничего не делает
            if !FONTS[i].0.is_empty() {
                a.cfg.font = FONTS[i].0.into();
            }
        }
        Command::Font2(i) => a.cfg.font2 = FONTS2[i].0.into(),
        Command::Backdrop(i) => a.cfg.backdrop = BACKDROPS[i].0,

        // ---- погода ----
        Command::WeatherOn => a.cfg.weather = !a.cfg.weather,
        Command::WeatherRefresh => {
            a.start_weather();
            return DONE;
        }
        Command::WeatherPos(i) => a.cfg.weather_position = POSITIONS[i].0,
        Command::WeatherMon(i) => a.cfg.weather_monitor = CLOCK_MONS[i].0,
        Command::WeatherScale(i) => a.cfg.weather_scale = SCALES[i],

        // ---- сама программа ----
        Command::Hotkeys => a.cfg.hotkeys = !a.cfg.hotkeys,
        Command::UiTheme(i) => a.cfg.ui_theme = UI_THEMES[i].0,
        Command::UiLang(i) => a.cfg.ui_lang = UI_LANGS[i].0,
        Command::UpdateAuto => a.cfg.update_check = !a.cfg.update_check,
        Command::Config => return Step::Done(After::Open(a.cfg_path().to_path_buf())),
        Command::Autostart => {
            if !set_autostart(!autostart_enabled()) {
                // причина уже в журнале; без уведомления это выглядело бы как «переключатель не нажался»
                a.balloon(
                    tr("Не удалось изменить автозапуск"),
                    tr("Windows не дала изменить запись автозапуска. Подробности — в журнале."),
                );
            }
            return DONE;
        }
        Command::Exit => return Step::Done(After::Quit),
        Command::Settings => return Step::Done(After::Settings),
        Command::UpdateNow => {
            a.start_update_install();
            return DONE;
        }
        Command::UpdateCheck => {
            a.start_update_check(true);
            return DONE;
        }
        Command::UpdatePage => {
            return Step::Done(match a.update_available() {
                Some(r) => After::Open(PathBuf::from(r.page.clone())),
                None => After::Nothing,
            })
        }
        Command::OpenLog => return Step::Done(After::Open(util::app_dir().join("wallclock.log"))),
        Command::Report => return Step::Done(After::Open(PathBuf::from(crash::issue_url()))),
        Command::OpenDir => return Step::Done(After::Open(util::app_dir())),
    }
    Step::Cfg
}

/// Выбрано видео номер `i` из найденных: оно становится текущим, и живые обои переходят на видео.
/// Списка за это время могло не стать (папку очистили) — тогда ничего не делаем.
fn pick_video(a: &mut App, i: usize) -> Step {
    if a.pick_video(i) {
        Step::Cfg
    } else {
        DONE
    }
}

#[cfg(test)]
mod tests {
    use super::toggle_in_list;

    // отметить / снять категорию в списке через запятую
    #[test]
    fn toggle_topics() {
        assert_eq!(toggle_in_list("", "nature"), "nature");
        assert_eq!(toggle_in_list("nature", "space"), "nature,space"); // новая — в конец
        assert_eq!(toggle_in_list("nature,space", "nature"), "space");
        assert_eq!(toggle_in_list("nature,space,cars", "space"), "nature,cars"); // порядок остальных не меняется
        assert_eq!(toggle_in_list("nature", "nature"), ""); // сняли последнюю — пусто («любые»)
                                                            // лишние запятые из файла настроек, поправленного руками, заодно убираются
        assert_eq!(toggle_in_list(",nature,,space,", "cars"), "nature,space,cars");
        // совпадение — только целиком: «car» не снимает «cars»
        assert_eq!(toggle_in_list("cars", "car"), "cars,car");
    }
}
