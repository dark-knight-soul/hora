// Раздел «Живые обои»: эффекты поверх обоев или видео вместо картинки.
use super::draw::Ctx;
use super::icons::Ic;
use super::pages::{scale, Page};
use super::theme::t_sec;
use super::F;
use crate::config::{LiveEffect, LiveMode};
use crate::i18n::tr;
use crate::live::Health;
use crate::menu::{Command, LIVE_DENSITY, LIVE_EFFECTS, LIVE_MODES, VIDEO_SOURCES};

/// Рисует раздел; возвращает полную высоту содержимого (для прокрутки).
pub(super) fn draw(c: &mut Ctx, pg: &mut Page, mut y: f32) -> f32 {
    let (x, w, sn) = (pg.x, pg.w, pg.sn);
    let cfg = &sn.cfg;
    let p = scale(pg.s);
    let modes: Vec<_> = LIVE_MODES
        .iter()
        .enumerate()
        .map(|(i, (v, t))| (tr(t).to_string(), Command::Live(i).id(), cfg.live == *v))
        .collect();
    let no_video = sn.videos_total == 0 && cfg.video.trim().is_empty();
    let status = live_status(cfg.live, sn.live, no_video);
    y = c.group(x, y, w, tr("Живые обои"), status, &modes);
    if cfg.live == LiveMode::Effects {
        let fx: Vec<_> = LIVE_EFFECTS
            .iter()
            .enumerate()
            .map(|(i, (v, t))| (tr(t).to_string(), Command::LiveEffect(i).id(), cfg.live_effect == *v))
            .collect();
        let hint = if cfg.live_effect == LiveEffect::Weather {
            tr("По погоде: в снегопад — снег, в дождь — дождь, ясной ночью — звёзды")
        } else {
            tr("Рисуется поверх обычных обоев и часов")
        };
        y = c.group(x, y, w, tr("Эффект"), hint, &fx);
        let dens: Vec<_> = LIVE_DENSITY
            .iter()
            .enumerate()
            .map(|(i, (v, t))| (tr(t).to_string(), Command::LiveDensity(i).id(), cfg.live_density == *v))
            .collect();
        y = c.group(x, y, w, tr("Сколько"), "", &dens);
    }
    if cfg.live == LiveMode::Video {
        y = video(c, pg, y);
    }
    if cfg.live != LiveMode::Off {
        y = c.toggle(
            x,
            y,
            w,
            tr("Замирать от батареи"),
            tr("На ноутбуке без зарядки живые обои не тратят заряд"),
            cfg.live_battery,
            Command::LiveBattery.id(),
        );
    }
    y + pg.scroll + p(20.0)
}

/// Настройки видеообоев: откуда брать, список найденных и кнопки; возвращает y под ними.
fn video(c: &mut Ctx, pg: &Page, mut y: f32) -> f32 {
    let (x, w, sn) = (pg.x, pg.w, pg.sn);
    let cfg = &sn.cfg;
    let p = scale(pg.s);
    let srcs: Vec<_> = VIDEO_SOURCES
        .iter()
        .enumerate()
        .map(|(i, (v, t))| (tr(t).to_string(), Command::VideoSource(i).id(), cfg.video_source == *v))
        .collect();
    y = c.group(
        x,
        y,
        w,
        tr("Откуда брать видео"),
        tr("Из Wallpaper Engine берутся только видеообои — сцены и веб-обои он показывает сам"),
        &srcs,
    );
    let list: Vec<_> = sn
        .videos
        .iter()
        .enumerate()
        .map(|(i, (t, on, we))| (video_label(t, *we), Command::VideoPick(i).id(), *on))
        .collect();
    let found = if list.is_empty() {
        tr("Пока ничего: положите mp4 или webm в папку с видео либо подпишитесь на видеообои в Wallpaper Engine").to_string()
    } else if sn.videos_total > list.len() {
        if crate::i18n::en() {
            format!(
                "Found: {}, showing the first {}. Use \"Next video\" for the rest",
                sn.videos_total,
                list.len()
            )
        } else {
            format!(
                "Найдено: {}, показаны первые {}. Остальные — кнопкой «Следующее видео»",
                sn.videos_total,
                list.len()
            )
        }
    } else {
        if crate::i18n::en() {
            format!("Found: {}. Click one to set it", list.len())
        } else {
            format!("Найдено: {}. Нажмите, чтобы поставить", list.len())
        }
    };
    y = c.card(x, y, w, |c, x, y, w| {
        let y = if list.is_empty() {
            // пусто: объяснение, что делать, длинное — не обрезаем его многоточием, а переносим
            let y = c.head(x, y, w, tr("Видео"), "") - p(8.0);
            y + c.message(x, y, w, p(20.0), p(60.0), &found, F::Small, t_sec()) + p(10.0)
        } else {
            c.head(x, y, w, tr("Видео"), &found)
        };
        let y = if list.is_empty() { y } else { c.chips(x, y, w, &list) + p(14.0) };
        c.btn_row(
            x,
            y,
            w,
            &[
                (tr("Следующее видео"), Command::VideoNext.id(), 1, Some(Ic::Next)),
                (tr("Папка с видео"), Command::VideoDir.id(), 0, Some(Ic::Folder)),
            ],
        )
    });
    y = c.toggle(
        x,
        y,
        w,
        tr("Менять видео вместе с обоями"),
        tr("С тем же интервалом, что и обычные обои (раздел «Обои»)"),
        cfg.video_rotate,
        Command::VideoRotate.id(),
    );
    y
}

/// Подпись видео на «таблетке»: длинное название обрезается до 34 знаков, у видео
/// из Wallpaper Engine в конце пометка «WE».
fn video_label(title: &str, we: bool) -> String {
    let mut s: String = title.chars().take(34).collect();
    if title.chars().count() > 34 {
        s.push('…');
    }
    if we {
        s = format!("{s} · WE");
    }
    s
}

/// Строка под заголовком «Живые обои»: что с ними сейчас. `no_video` — видео не выбрано и не найдено.
fn live_status(mode: LiveMode, health: Health, no_video: bool) -> &'static str {
    match (mode, health) {
        (LiveMode::Off, _) => tr("Выключены — программа занимает минимум памяти"),
        (_, Health::Running) => tr("Работают. Замирают, когда рабочий стол закрыт окнами или экран заблокирован"),
        // видео выбрано, а показывать нечего: раньше здесь бесконечно стояло «Запускаются…»
        (LiveMode::Video, _) if no_video => tr("Не запущены: видео не найдено"),
        // процесс не запустился или сразу закрывается: и здесь раньше вечно стояло «Запускаются…»
        (_, Health::Failed) => tr("Не удалось запустить. Подробности — в журнале"),
        (_, Health::Waiting) => tr("Запускаются…"),
    }
}

#[cfg(test)]
mod tests {
    use super::{live_status, video_label};
    use crate::config::LiveMode;
    use crate::i18n::tr;
    use crate::live::Health;

    #[test]
    fn live_status_tells_what_is_going_on() {
        let off = tr("Выключены — программа занимает минимум памяти");
        let failed = tr("Не удалось запустить. Подробности — в журнале");
        let starting = tr("Запускаются…");
        let running = tr("Работают. Замирают, когда рабочий стол закрыт окнами или экран заблокирован");
        // выключены — что бы ни было с процессом
        for h in [Health::Running, Health::Waiting, Health::Failed] {
            assert_eq!(live_status(LiveMode::Off, h, false), off);
        }
        for mode in [LiveMode::Effects, LiveMode::Video] {
            assert_eq!(live_status(mode, Health::Running, false), running);
            assert_eq!(live_status(mode, Health::Waiting, false), starting);
            // не запустились — так и пишем, а не «Запускаются…» без конца
            assert_eq!(live_status(mode, Health::Failed, false), failed);
        }
        // видео нет: дело не в запуске, а в том, что показывать нечего
        let none = tr("Не запущены: видео не найдено");
        assert_eq!(live_status(LiveMode::Video, Health::Waiting, true), none);
        assert_eq!(live_status(LiveMode::Video, Health::Failed, true), none);
        // эффектам видео не нужны
        assert_eq!(live_status(LiveMode::Effects, Health::Waiting, true), starting);
    }

    #[test]
    fn short_title_is_shown_as_is() {
        assert_eq!(video_label("Rain", false), "Rain");
        assert_eq!(video_label("", false), "");
        let exactly: String = "a".repeat(34);
        assert_eq!(video_label(&exactly, false), exactly, "ровно 34 знака — ещё без многоточия");
    }

    #[test]
    fn long_title_is_cut_to_34_characters() {
        let long: String = "b".repeat(35);
        assert_eq!(video_label(&long, false), format!("{}…", "b".repeat(34)));
        // считаем знаки, а не байты: русское название не режется посреди буквы
        let ru: String = "я".repeat(40);
        let label = video_label(&ru, false);
        assert_eq!(label.chars().count(), 35);
        assert!(label.starts_with(&"я".repeat(34)) && label.ends_with('…'));
    }

    #[test]
    fn wallpaper_engine_videos_get_a_mark() {
        assert_eq!(video_label("Rain", true), "Rain · WE");
        let long: String = "c".repeat(50);
        assert_eq!(video_label(&long, true), format!("{}… · WE", "c".repeat(34)));
    }
}
