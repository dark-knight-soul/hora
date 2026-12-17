// Раздел «Категории»: темы картинок и расписание тем по времени суток.
use super::draw::Ctx;
use super::pages::{scale, Page};
use super::theme::t_sec;
use super::F;
use crate::config::{self, Source};
use crate::i18n::tr;
use crate::menu::{Command, SchedPick};
use crate::{clock, wallpaper};
use windows_sys::Win32::Graphics::Gdi::{DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER};

/// Текущий час по местному времени.
fn clock_hour() -> u32 {
    // SAFETY: SYSTEMTIME — простая структура из чисел, нули для неё корректны.
    let mut st: clock::SysTime = unsafe { std::mem::zeroed() };
    // SAFETY: GetLocalTime заполняет переданную структуру целиком.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st) };
    st.wHour as u32
}

/// Рисует раздел; возвращает полную высоту содержимого (для прокрутки).
pub(super) fn draw(c: &mut Ctx, pg: &mut Page, mut y: f32) -> f32 {
    let (x, w) = (pg.x, pg.w);
    let cfg = &pg.sn.cfg;
    let p = scale(pg.s);
    let chosen: Vec<&str> = cfg.topics.split(',').filter(|s| !s.is_empty()).collect();
    let mut items = vec![(
        tr("Любые (популярное)").to_string(),
        Command::TopicAny.id(),
        chosen.is_empty() && cfg.query.trim().is_empty(),
    )];
    items.extend(
        wallpaper::TOPICS
            .iter()
            .enumerate()
            .map(|(i, t)| (tr(t.title()).to_string(), Command::Topic(i).id(), chosen.contains(&t.id()))),
    );
    y = c.group(
        x,
        y,
        w,
        tr("Темы"),
        tr("Каждый раз берётся случайная из отмеченных. Картинки — wallhaven.cc"),
        &items,
    );
    if chosen.is_empty() && !cfg.query.trim().is_empty() {
        c.text(
            x + p(4.0),
            y,
            w,
            p(20.0),
            &(if crate::i18n::en() {
                format!("A custom query from config.ini is active: \"{}\"", cfg.query.trim())
            } else {
                format!("Сейчас действует свой запрос из config.ini: «{}»", cfg.query.trim())
            }),
            F::Small,
            t_sec(),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        y += p(26.0);
    }
    if cfg.source == Source::Folder {
        c.text(
            x + p(4.0),
            y,
            w,
            p(20.0),
            tr("Сейчас обои берутся из вашей папки — выбор темы переключит источник на Wallhaven."),
            F::Small,
            t_sec(),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        y += p(26.0);
    }

    // ---- расписание: свои категории на утро, день, вечер и ночь ----
    y = c.toggle(
        x,
        y,
        w,
        tr("Менять темы по времени суток"),
        tr("Утром природа, вечером закаты, ночью космос — обои меняются сами"),
        cfg.schedule,
        Command::SchedOn.id(),
    );
    if cfg.schedule {
        y = schedule(c, pg, y);
    }
    y + pg.scroll + p(20.0)
}

/// Расписание: свои категории на утро, день, вечер и ночь; возвращает y под ним.
fn schedule(c: &mut Ctx, pg: &Page, mut y: f32) -> f32 {
    let (x, w) = (pg.x, pg.w);
    let cfg = &pg.sn.cfg;
    let p = scale(pg.s);
    let hours = cfg.slot_hours();
    let now = cfg.slot_at(clock_hour());
    for slot in 0..4 {
        let chosen: Vec<&str> = cfg.topics_slot[slot].split(',').filter(|s| !s.is_empty()).collect();
        let same = Command::sched(slot, SchedPick::Same).id();
        let mut items = vec![(tr("Как основные").to_string(), same, chosen.is_empty())];
        items.extend(wallpaper::TOPICS.iter().enumerate().map(|(i, t)| {
            let id = Command::sched(slot, SchedPick::Topic(i)).id();
            (tr(t.title()).to_string(), id, chosen.contains(&t.id()))
        }));
        let (from, to) = (hours[slot], if slot == 3 { hours[0] } else { hours[slot + 1] });
        let title = format!(
            "{} · {}:00–{}:00{}",
            tr(config::SLOTS[slot]),
            from % 24,
            to % 24,
            if slot == now { tr(" — сейчас") } else { "" }
        );
        let hint = if chosen.is_empty() {
            tr("Берутся основные темы, отмеченные выше")
        } else {
            ""
        };
        y = c.group(x, y, w, &title, hint, &items);
    }
    c.text(
        x + p(4.0),
        y,
        w,
        p(20.0),
        tr("Часы начала утра, дня, вечера и ночи меняются в config.ini (schedule_hours)."),
        F::Small,
        t_sec(),
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
    y += p(26.0);
    y
}
