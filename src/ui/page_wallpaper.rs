// Раздел «Обои»: что сейчас на рабочем столе, избранное и скрытые, источник, интервал и анимация смены.
use super::draw::Ctx;
use super::icons::Ic;
use super::pages::{scale, Page};
use super::preview::get_thumb;
use super::theme::{argb_of, card, mix_argb, outline, over, over_hover, over_icon, t_error, t_main, t_sec};
use super::F;
use crate::config::WallMode;
use crate::i18n::tr;
use crate::menu::{Command, ANIMS, ANIM_SPEEDS, FAV_MIXES, INTERVALS, SOURCES};
use crate::{clock, util};
use windows_sys::Win32::Graphics::Gdi::{DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER};

/// Рисует раздел; возвращает полную высоту содержимого (для прокрутки).
pub(super) fn draw(c: &mut Ctx, pg: &mut Page, mut y: f32) -> f32 {
    let (x, w, sn) = (pg.x, pg.w, pg.sn);
    let cfg = &sn.cfg;
    let p = scale(pg.s);
    // главная карточка: миниатюры текущих обоев, подписи и кнопки.
    // В узкой колонке (маленькое окно, крупный текст) миниатюра уступает место подписям справа,
    // а кнопки переносятся на вторую строку — раньше подписи обрезались, а кнопки вылезали за край окна.
    let tw = p(288.0).min(w - p(54.0) - p(214.0)).max(p(200.0));
    let th = tw * 9.0 / 16.0;
    let buttons = current_buttons(sn.cur_fav);
    let card_h = p(18.0) + th + p(16.0) + c.btn_row_h(w - p(36.0), &buttons) + p(18.0);
    c.fill_rr(x, y, w, card_h, p(16.0), card());
    c.edge(x, y, w, card_h, p(16.0), 0, false);
    let mons = clock::monitors();
    let per = cfg.wall_mode != WallMode::Same && mons.len() > 1;
    let n = if per { mons.len().min(2) } else { 1 };
    current_card(c, pg, y, tw, &buttons);
    let thumbs_y = y + p(18.0);
    y += card_h + p(12.0);
    y = c.toggle(
        x,
        y,
        w,
        tr("Пауза автосмены"),
        tr("Обои не будут меняться сами, пока пауза включена"),
        cfg.paused,
        Command::Pause.id(),
    );

    y = favorites_card(c, pg, y);
    y = lists(c, pg, y);

    // миниатюры обоев (по одной на монитор в режиме «разные» или «единые»)
    let content_h = y + pg.scroll + p(20.0);
    let mut list: Vec<(f32, f32, f32, f32, usize)> = Vec::new();
    let mut ix = x + p(18.0);
    for mi in 0..n {
        let ew = if n == 2 { (tw - p(8.0)) / 2.0 } else { tw };
        let eh = ew * 9.0 / 16.0;
        list.push((ix, thumbs_y + (th - eh) / 2.0, ew, eh, mi));
        ix += ew + p(8.0);
    }
    for &(ix, iy, ew, eh, mi) in &list {
        if let Some(img) = get_thumb(pg.thumbs, &sn.cache, mi, ew as i32, eh as i32) {
            c.image(img, ix, iy, ew, eh, p(12.0));
        }
    }
    // разные обои на мониторах — на каждой миниатюре свои ♥ и «не показывать»
    if sn.per_mon {
        mon_buttons(c, pg, &list);
    }
    content_h
}

/// Кнопка в ряду: (подпись, номер, вид, значок) — как у Ctx::btn.
type Button = (&'static str, usize, u8, Option<Ic>);

/// Кнопки главной карточки; cur_fav — текущие обои уже в избранном.
fn current_buttons(cur_fav: bool) -> [Button; 3] {
    let fav = if cur_fav {
        (tr("В избранном"), Ic::HeartFull)
    } else {
        (tr("В избранное"), Ic::Heart)
    };
    [
        (tr("Следующие обои"), Command::Next.id(), 1, Some(Ic::Next)),
        (fav.0, Command::Fav.id(), 0, Some(fav.1)),
        (tr("Не показывать"), Command::Ban.id(), 0, Some(Ic::Ban)),
    ]
}

/// Главная карточка: подписи справа от миниатюр шириной tw и кнопки под ними (фон карточки уже нарисован).
fn current_card(c: &mut Ctx, pg: &Page, y: f32, tw: f32, buttons: &[Button]) {
    let (x, w, sn) = (pg.x, pg.w, pg.sn);
    let cfg = &sn.cfg;
    let p = scale(pg.s);
    let info_x = x + tw + p(36.0);
    let info_w = w - tw - p(54.0);
    c.text(
        info_x,
        y + p(22.0),
        info_w,
        p(22.0),
        tr("Сейчас на рабочем столе"),
        F::H2,
        t_main(),
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
    let names: Vec<String> = sn
        .current
        .iter()
        .filter_map(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .collect();
    let names = if names.is_empty() { "—".to_string() } else { names.join(", ") };
    c.text(
        info_x,
        y + p(48.0),
        info_w,
        p(20.0),
        &names,
        F::Small,
        t_sec(),
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
    let next = if cfg.paused {
        tr("Автосмена на паузе").to_string()
    } else if cfg.interval_min == 0 {
        tr("Автосмена выключена — только вручную").to_string()
    } else {
        let min = minutes_left(cfg, sn.last_change, util::now_unix()).unwrap_or(0);
        // число убывает само — окно по таймеру перерисует только эту строку
        if !c.dry {
            c.next_min = Some((min, c.rect(info_x, y + p(77.0), info_w, p(20.0))));
        }
        if crate::i18n::en() {
            format!("Next wallpaper in {min} min")
        } else {
            format!("Следующие обои через {min} мин")
        }
    };
    c.icon(Ic::Clock, info_x, y + p(78.0), p(18.0), argb_of(t_sec()), card());
    c.text(
        info_x + p(26.0),
        y + p(77.0),
        info_w - p(26.0),
        p(20.0),
        &next,
        F::Small,
        t_sec(),
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
    let by = y + p(18.0) + tw * 9.0 / 16.0 + p(16.0);
    if sn.status_failed {
        // сменить обои не удалось — говорим почему; длинное объяснение переносим на свободное
        // место над кнопками, а не обрезаем
        let room = by - p(8.0) - (y + p(104.0));
        c.message(info_x, y + p(104.0), info_w, p(20.0), room, &sn.status, F::Small, t_error());
    }
    c.btn_row(x + p(18.0), by, w - p(36.0), buttons);
}

/// Сколько минут осталось до автосмены обоев (с округлением вверх); last_change и now — время
/// прошлой смены и текущее, в секундах. None — автосмена на паузе или выключена: считать нечего.
pub(super) fn minutes_left(cfg: &crate::config::Config, last_change: u64, now: u64) -> Option<u64> {
    if cfg.paused || cfg.interval_min == 0 {
        return None;
    }
    let left = (cfg.interval_min as u64 * 60).saturating_sub(now.saturating_sub(last_change));
    Some(left.div_ceil(60))
}

/// Карточка «Избранное и скрытые»; возвращает y под ней.
fn favorites_card(c: &mut Ctx, pg: &Page, mut y: f32) -> f32 {
    let (x, w, sn) = (pg.x, pg.w, pg.sn);
    let cfg = &sn.cfg;
    let p = scale(pg.s);
    let mixes: Vec<_> = FAV_MIXES
        .iter()
        .enumerate()
        .map(|(i, (v, t))| (tr(t).to_string(), Command::FavMix(i).id(), cfg.favorites_mix == *v))
        .collect();
    let fav_hint = if crate::i18n::en() {
        format!("In favorites: {} · hidden: {}", sn.fav_count, sn.ban_count)
    } else {
        format!("В избранном: {} · скрыто: {}", sn.fav_count, sn.ban_count)
    };
    y = c.card(x, y, w, |c, x, y, w| {
        let y = c.head(x, y, w, tr("Избранное и скрытые"), &fav_hint);
        let y = c.head(x, y + p(4.0), w, tr("Показывать избранное среди новых обоев"), "");
        let y = c.chips(x, y, w, &mixes) + p(14.0);
        let mut y = c.btn_row(
            x,
            y,
            w,
            &[
                (tr("Открыть избранное"), Command::FavDir.id(), 0, Some(Ic::Heart)),
                (tr("Моя папка"), Command::Folder.id(), 0, Some(Ic::Folder)),
                (tr("Список скрытых"), Command::BanOpen.id(), 0, Some(Ic::List)),
            ],
        );
        if sn.can_undo {
            y += p(8.0);
            c.btn(x, y, tr("Вернуть последние скрытые"), Command::BanUndo.id(), 0, Some(Ic::Refresh));
            y += p(38.0);
        }
        y
    });
    y
}

/// Откуда брать обои, как часто менять и с какой анимацией; возвращает y под карточками.
fn lists(c: &mut Ctx, pg: &Page, mut y: f32) -> f32 {
    let (x, w) = (pg.x, pg.w);
    let cfg = &pg.sn.cfg;
    let p = scale(pg.s);
    let items: Vec<_> = SOURCES
        .iter()
        .enumerate()
        .map(|(i, (v, t))| (tr(t).to_string(), Command::Source(i).id(), cfg.source == *v))
        .collect();
    y = c.group(x, y, w, tr("Откуда брать обои"), "", &items);
    let items: Vec<_> = INTERVALS
        .iter()
        .enumerate()
        .map(|(i, (v, t))| (tr(t).to_string(), Command::Interval(i).id(), cfg.interval_min == *v))
        .collect();
    y = c.group(x, y, w, tr("Менять каждые"), "", &items);
    let anims: Vec<_> = ANIMS
        .iter()
        .enumerate()
        .map(|(i, (v, t))| (tr(t).to_string(), Command::Anim(i).id(), cfg.anim == *v))
        .collect();
    let speeds: Vec<_> = ANIM_SPEEDS
        .iter()
        .enumerate()
        .map(|(i, (v, t))| (tr(t).to_string(), Command::AnimSpeed(i).id(), cfg.anim_ms == *v))
        .collect();
    y = c.card(x, y, w, |c, x, y, w| {
        let y = c.head(
            x,
            y,
            w,
            tr("Анимация смены"),
            tr("Эффекты делает сама Windows — процессор почти не тратится"),
        );
        let y = c.chips(x, y, w, &anims) + p(14.0);
        let y = c.head(x, y, w, tr("Скорость"), "");
        c.chips(x, y, w, &speeds)
    });
    y
}

/// Кнопки «♥» и «не показывать» на каждой миниатюре (когда на мониторах разные обои).
/// list — места миниатюр: (x, y, ширина, высота, номер монитора).
fn mon_buttons(c: &mut Ctx, pg: &Page, list: &[(f32, f32, f32, f32, usize)]) {
    let sn = pg.sn;
    let p = scale(pg.s);
    for &(ix, iy, ew, eh, mi) in list {
        let r = p(15.0);
        let cy = iy + eh - r - p(8.0);
        let ban_x = ix + ew - r - p(8.0);
        let fav_x = ban_x - r * 2.0 - p(6.0);
        let fav = sn.mon_favs.get(mi).copied().unwrap_or(false);
        for (cx, id, ic) in [
            (fav_x, Command::FavMon(mi).id(), if fav { Ic::HeartFull } else { Ic::Heart }),
            (ban_x, Command::BanMon(mi).id(), Ic::Ban),
        ] {
            let bg = mix_argb(over(), over_hover(), c.hv(id));
            c.circle(cx, cy, r, bg);
            if let Some(line) = outline() {
                // высокая контрастность: кнопка поверх картинки видна по ободку
                c.ring(cx, cy, r - p(0.5), line, p(if c.hv(id) > 0.5 { 2.0 } else { 1.0 }));
            }
            c.icon(ic, cx - p(9.0), cy - p(9.0), p(18.0), over_icon(), bg);
            c.hit(cx - r, cy - r, r * 2.0, r * 2.0, id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn minutes_until_the_next_wallpaper_round_up() {
        let mut cfg = Config {
            paused: false,
            interval_min: 30,
            ..Config::default()
        };
        // только что сменили — все 30 минут впереди
        assert_eq!(minutes_left(&cfg, 1000, 1000), Some(30));
        // прошла секунда — всё ещё «30 мин» (29 с хвостиком округляются вверх)
        assert_eq!(minutes_left(&cfg, 1000, 1001), Some(30));
        assert_eq!(minutes_left(&cfg, 1000, 1060), Some(29));
        assert_eq!(minutes_left(&cfg, 1000, 1000 + 30 * 60 - 1), Some(1));
        // срок вышел (или часы компьютера перевели) — ноль, без ухода в минус
        assert_eq!(minutes_left(&cfg, 1000, 1000 + 30 * 60), Some(0));
        assert_eq!(minutes_left(&cfg, 1000, 99_999_999), Some(0));
        assert_eq!(minutes_left(&cfg, 1000, 10), Some(30), "время пошло назад");
        // на паузе и при выключенной автосмене считать нечего
        cfg.paused = true;
        assert_eq!(minutes_left(&cfg, 1000, 1060), None);
        cfg.paused = false;
        cfg.interval_min = 0;
        assert_eq!(minutes_left(&cfg, 1000, 1060), None);
    }
}
