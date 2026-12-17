// Разделы «Часы» (стиль и поведение) и «Оформление» (цвет, подложка, размер, положение, шрифты).
use super::draw::Ctx;
use super::pages::{scale, Page};
use super::theme::{accent, argb, hover_ring, mix_argb, swatch_ring, t_main, t_sec};
use super::F;
use super::SLIDER_PLATE;
use crate::config::{self, Backdrop, Style};
use crate::i18n::tr;
use crate::menu::{Command, BACKDROPS, COLORS, FONTS, FONTS2, LANGS, OPACITIES, SCALES, STYLES};
use windows_sys::Win32::Graphics::Gdi::{DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER};

/// Рисует раздел «Часы»; возвращает полную высоту содержимого (для прокрутки).
pub(super) fn draw_clock(c: &mut Ctx, pg: &mut Page, mut y: f32) -> f32 {
    let (x, w) = (pg.x, pg.w);
    let cfg = &pg.sn.cfg;
    let p = scale(pg.s);
    y = pg.preview(c, y);
    y = c.toggle(
        x,
        y,
        w,
        tr("Показывать часы"),
        tr("Большие часы на рабочем столе, под иконками"),
        cfg.clock,
        Command::ClockOn.id(),
    );
    let items: Vec<_> = STYLES
        .iter()
        .enumerate()
        .map(|(i, (v, t))| (tr(t).to_string(), Command::Style(i).id(), cfg.style == *v))
        .collect();
    y = c.group(x, y, w, tr("Стиль"), "", &items);
    if cfg.style == Style::Pixel {
        y = c.toggle(
            x,
            y,
            w,
            tr("Свечение точек"),
            tr("Мягкий ореол вокруг точек — как у настоящего табло"),
            cfg.pixel_glow,
            Command::Glow.id(),
        );
    }
    if cfg.style.is_pixel_font() {
        y = c.toggle(
            x,
            y,
            w,
            tr("Мигающее двоеточие"),
            tr("Часы перерисовываются раз в секунду"),
            cfg.blink_colon,
            Command::Blink.id(),
        );
    }
    y = c.toggle(
        x,
        y,
        w,
        tr("Секунды"),
        tr("Часы обновляются раз в секунду вместо раза в минуту"),
        cfg.seconds,
        Command::Seconds.id(),
    );
    y = c.toggle(x, y, w, tr("24-часовой формат"), "", cfg.is_24h(), Command::H24.id());
    y = c.toggle(
        x,
        y,
        w,
        tr("Тень под текстом"),
        tr("Помогает читать часы на светлых обоях"),
        cfg.shadow,
        Command::Shadow.id(),
    );
    let items: Vec<_> = LANGS
        .iter()
        .enumerate()
        .map(|(i, (v, t))| (tr(t).to_string(), Command::Lang(i).id(), cfg.lang == *v))
        .collect();
    y = c.group(x, y, w, tr("Язык"), "", &items);
    y + pg.scroll + p(20.0)
}

/// Рисует раздел «Оформление»; возвращает полную высоту содержимого (для прокрутки).
pub(super) fn draw_look(c: &mut Ctx, pg: &mut Page, mut y: f32) -> f32 {
    let (x, w) = (pg.x, pg.w);
    let cfg = &pg.sn.cfg;
    let p = scale(pg.s);
    y = pg.preview(c, y);
    y = colors_card(c, pg, y);
    y = backdrop_card(c, pg, y);
    let items: Vec<_> = OPACITIES
        .iter()
        .enumerate()
        .map(|(i, v)| (format!("{v}%"), Command::Opacity(i).id(), cfg.opacity == *v))
        .collect();
    y = c.group(x, y, w, tr("Непрозрачность"), "", &items);
    let items: Vec<_> = SCALES
        .iter()
        .enumerate()
        .map(|(i, v)| (format!("{v}%"), Command::Scale(i).id(), cfg.scale == *v))
        .collect();
    y = c.group(x, y, w, tr("Размер"), "", &items);
    y = c.card(x, y, w, |c, x, y, w| {
        let y = c.head(x, y, w, tr("Положение на экране"), "");
        c.pos_grid(x, y, w, cfg.position, Command::Pos)
    });
    let cur = if cfg.font.is_empty() { "auto" } else { cfg.font.as_str() };
    let items: Vec<_> = FONTS
        .iter()
        .enumerate()
        .filter(|(_, (v, _))| !v.is_empty())
        .map(|(i, (v, t))| {
            (
                tr(t).split(" — ").next().unwrap_or(t).to_string(),
                Command::Font(i).id(),
                cur.eq_ignore_ascii_case(v),
            )
        })
        .collect();
    let pixel_style = cfg.style.is_pixel_font();
    let hint = if pixel_style {
        tr("Сейчас не действует: в пиксельных стилях шрифт задан самим стилем")
    } else {
        tr("Michroma — только латиница; для русского выбирайте любой другой")
    };
    y = c.group(x, y, w, tr("Шрифт времени"), hint, &items);
    let cur2 = if cfg.font2.is_empty() { "auto" } else { cfg.font2.as_str() };
    let items: Vec<_> = FONTS2
        .iter()
        .enumerate()
        .map(|(i, (v, t))| (tr(t).to_string(), Command::Font2(i).id(), cur2.eq_ignore_ascii_case(v)))
        .collect();
    y = c.group(x, y, w, tr("Шрифт подписей"), tr("Дата и день недели"), &items);
    y + pg.scroll + p(20.0)
}

/// Карточка «Цвет»: кружки-образцы; возвращает y под ней.
fn colors_card(c: &mut Ctx, pg: &Page, mut y: f32) -> f32 {
    let (x, w) = (pg.x, pg.w);
    let cfg = &pg.sn.cfg;
    let p = scale(pg.s);
    let cname = COLORS
        .iter()
        .find(|(v, _)| *v == cfg.color)
        .map(|(_, t)| tr(t))
        .unwrap_or(tr("свой цвет из config.ini"));
    y = c.card(x, y, w, |c, x, y, w| {
        let y = c.head(x, y, w, tr("Цвет"), cname);
        let r = p(15.0);
        let step = r * 2.0 + p(12.0);
        let per_row = ((w + p(12.0)) / step).floor().max(1.0) as usize;
        c.group_begin(false);
        for (i, (v, _)) in COLORS.iter().enumerate() {
            let id = Command::Color(i).id();
            let sx = x + r + p(4.0) + (i % per_row) as f32 * step;
            let cy = y + r + p(4.0) + (i / per_row) as f32 * step;
            if *v == config::COLOR_AUTO {
                // «авто»: половина светлая, половина тёмная
                c.circle(sx, cy, r, argb(28, 30, 34));
                c.half_left(sx, cy, r, argb(255, 255, 255));
            } else {
                c.circle(sx, cy, r, 0xFF00_0000 | v);
            }
            c.ring(sx, cy, r, swatch_ring(), 1.0);
            if cfg.color == *v {
                c.ring(sx, cy, r + p(4.5), accent(), p(2.5));
            } else if c.hv(id) > 0.02 {
                c.ring(
                    sx,
                    cy,
                    r + p(4.0),
                    mix_argb(hover_ring() & 0x00FF_FFFF, hover_ring(), c.hv(id)),
                    p(1.5),
                );
            }
            c.hit_as(
                sx - r - p(4.0),
                cy - r - p(4.0),
                r * 2.0 + p(8.0),
                r * 2.0 + p(8.0),
                id,
                -1.0,
                cfg.color == *v,
            );
        }
        c.group_end();
        let rows = COLORS.len().div_ceil(per_row);
        y + rows as f32 * step + p(2.0)
    });
    y
}

/// Карточка «Подложка под часами» с ползунком прозрачности; возвращает y под ней.
fn backdrop_card(c: &mut Ctx, pg: &Page, mut y: f32) -> f32 {
    let (x, w) = (pg.x, pg.w);
    let cfg = &pg.sn.cfg;
    let p = scale(pg.s);
    let items: Vec<_> = BACKDROPS
        .iter()
        .enumerate()
        .map(|(i, (v, t))| (tr(t).to_string(), Command::Backdrop(i).id(), cfg.backdrop == *v))
        .collect();
    let transp = 100 - cfg.backdrop_opacity.clamp(10, 100);
    y = c.card(x, y, w, |c, x, y, w| {
        let y = c.head(
            x,
            y,
            w,
            tr("Подложка под часами"),
            tr("Матовое стекло: размытые обои под текстом — читается на любом фоне"),
        );
        let mut y = c.chips(x, y, w, &items);
        if cfg.backdrop != Backdrop::Off {
            // ползунок прозрачности: 0% — плотное стекло, 90% — почти невидимое
            y += p(16.0);
            c.text(
                x,
                y,
                w,
                p(22.0),
                tr("Прозрачность подложки"),
                F::Body,
                t_main(),
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
            c.text(
                x,
                y,
                w,
                p(22.0),
                &format!("{transp}%"),
                F::Body,
                t_sec(),
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
            );
            y += p(28.0);
            c.slider(x, y, w, transp as f32 / 90.0, SLIDER_PLATE);
            y += p(28.0);
        }
        y
    });
    y
}
