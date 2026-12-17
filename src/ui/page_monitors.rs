// Раздел «Мониторы»: схема расположения экранов, где показывать часы и как раскладывать обои.
use super::draw::Ctx;
use super::pages::{scale, Page};
use super::preview::get_thumb;
use super::theme::{accent, card, mon_frame, t_sec, t_tag, tag};
use super::F;
use crate::clock;
use crate::i18n::tr;
use crate::menu::{Command, CLOCK_MONS, WALL_MODES};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_SINGLELINE, DT_VCENTER};

/// Рисует раздел; возвращает полную высоту содержимого (для прокрутки).
pub(super) fn draw(c: &mut Ctx, pg: &mut Page, mut y: f32) -> f32 {
    let (x, w) = (pg.x, pg.w);
    let cfg = &pg.sn.cfg;
    let p = scale(pg.s);
    let mons = clock::monitors();
    y = scheme(c, pg, &mons, y);
    c.text(
        x + p(4.0),
        y,
        w,
        p(20.0),
        tr("Цветная рамка — мониторы, на которых сейчас показываются часы"),
        F::Small,
        t_sec(),
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    y += p(30.0);
    if mons.len() > 1 {
        let items: Vec<_> = CLOCK_MONS
            .iter()
            .enumerate()
            .map(|(i, (v, t))| (tr(t).to_string(), Command::ClockMon(i).id(), cfg.clock_monitor == *v))
            .collect();
        y = c.group(x, y, w, tr("Часы на мониторе"), "", &items);
        let items: Vec<_> = WALL_MODES
            .iter()
            .enumerate()
            .map(|(i, (v, t))| (tr(t).to_string(), Command::WallMode(i).id(), cfg.wall_mode == *v))
            .collect();
        y = c.group(
            x,
            y,
            w,
            tr("Обои на мониторах"),
            tr("Единые — одна широкая картинка продолжается с экрана на экран"),
            &items,
        );
    } else {
        // в узком окне строка не помещается — переносим её, а не обрезаем
        let note = tr("Подключён один монитор — дополнительные настройки появятся, когда подключите второй.");
        y += c.message(x + p(4.0), y, w - p(4.0), p(20.0), p(60.0), note, F::Body, t_sec()) + p(4.0);
    }
    y + pg.scroll + p(20.0)
}

/// Схема расположения мониторов с миниатюрами обоев и подписями; возвращает y под ней.
fn scheme(c: &mut Ctx, pg: &mut Page, mons: &[clock::Mon], mut y: f32) -> f32 {
    let (x, w, sn) = (pg.x, pg.w, pg.sn);
    let cfg = &sn.cfg;
    let p = scale(pg.s);
    // схема расположения мониторов
    let vs = mons.iter().fold(mons[0].rect, |a, m| RECT {
        left: a.left.min(m.rect.left),
        top: a.top.min(m.rect.top),
        right: a.right.max(m.rect.right),
        bottom: a.bottom.max(m.rect.bottom),
    });
    let (vw, vh) = (((vs.right - vs.left) as f32).max(1.0), ((vs.bottom - vs.top) as f32).max(1.0));
    let box_h = p(240.0);
    let k = ((w - p(48.0)) / vw).min((box_h - p(48.0)) / vh);
    let ox = x + (w - vw * k) / 2.0;
    let oy = y + (box_h - vh * k) / 2.0;
    c.fill_rr(x, y, w, box_h, p(16.0), card());
    c.edge(x, y, w, box_h, p(16.0), 0, false);
    let mut tiles = Vec::new();
    for (i, m) in mons.iter().enumerate() {
        let mx = ox + (m.rect.left - vs.left) as f32 * k + p(4.0);
        let my = oy + (m.rect.top - vs.top) as f32 * k + p(4.0);
        let mw = (m.rect.right - m.rect.left) as f32 * k - p(8.0);
        let mh = (m.rect.bottom - m.rect.top) as f32 * k - p(8.0);
        tiles.push((i, mx, my, mw, mh, *m));
    }
    for (i, mx, my, mw, mh, m) in &tiles {
        if let Some(img) = get_thumb(pg.thumbs, &sn.cache, *i, *mw as i32, *mh as i32) {
            c.image(img, *mx, *my, *mw, *mh, p(10.0));
        }
        let clock_here = clock::clock_targets(cfg, mons).contains(i) && cfg.clock;
        c.stroke_rr(*mx, *my, *mw, *mh, p(10.0), if clock_here { accent() } else { mon_frame() }, p(2.0));
        let label = format!(
            "{}{}  ·  {}×{}",
            i + 1,
            if m.primary { tr(" (основной)") } else { "" },
            m.rect.right - m.rect.left,
            m.rect.bottom - m.rect.top
        );
        let lw = c.text_w(&label, F::Small) + p(18.0);
        c.fill_rr(*mx + p(8.0), *my + p(8.0), lw, p(24.0), p(12.0), tag());
        c.edge(*mx + p(8.0), *my + p(8.0), lw, p(24.0), p(12.0), 0, false);
        c.text(
            *mx + p(8.0),
            *my + p(8.0),
            lw,
            p(24.0),
            &label,
            F::Small,
            t_tag(),
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
    }
    y += box_h + p(10.0);
    y
}
