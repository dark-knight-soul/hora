// Раздел «Погода»: включение виджета, поиск города, текущая погода, положение и размер.
use super::draw::Ctx;
use super::icons::Ic;
use super::pages::{scale, Page};
use super::theme::{argb_of, bg, card, field_border, t_error, t_main, t_sec};
use super::F;
use super::{CITY_EDIT, CITY_PICK, CITY_SEARCH};
use crate::i18n::tr;
use crate::menu::{Command, CLOCK_MONS, SCALES};
use crate::{clock, weather};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER};

/// Рисует раздел; возвращает полную высоту содержимого (для прокрутки).
pub(super) fn draw(c: &mut Ctx, pg: &mut Page, mut y: f32) -> f32 {
    let (x, w) = (pg.x, pg.w);
    let cfg = &pg.sn.cfg;
    let p = scale(pg.s);
    y = pg.preview(c, y);
    y = c.toggle(
        x,
        y,
        w,
        tr("Показывать погоду"),
        tr("Данные open-meteo.com, обновление раз в 30 минут"),
        cfg.weather,
        Command::WeatherOn.id(),
    );

    y = city_card(c, pg, y);
    y = now_card(c, pg, y);

    y = c.card(x, y, w, |c, x, y, w| {
        let y = c.head(x, y, w, tr("Положение на экране"), tr("Можно поставить в другой угол, чем часы"));
        c.pos_grid(x, y, w, cfg.weather_position, Command::WeatherPos)
    });
    let mons = clock::monitors();
    if mons.len() > 1 {
        let items: Vec<_> = CLOCK_MONS
            .iter()
            .enumerate()
            .map(|(i, (v, t))| (tr(t).to_string(), Command::WeatherMon(i).id(), cfg.weather_monitor == *v))
            .collect();
        y = c.group(x, y, w, tr("На мониторе"), "", &items);
    }
    let items: Vec<_> = SCALES
        .iter()
        .enumerate()
        .map(|(i, v)| (format!("{v}%"), Command::WeatherScale(i).id(), cfg.weather_scale == *v))
        .collect();
    y = c.group(x, y, w, tr("Размер"), "", &items);
    y + pg.scroll + p(20.0)
}

/// Карточка «Город»: поле ввода, кнопка «Найти» и найденные варианты; возвращает y под ней.
/// Заодно сообщает окну (pg.edit_rect), куда поставить настоящее поле ввода Windows.
fn city_card(c: &mut Ctx, pg: &mut Page, mut y: f32) -> f32 {
    let (x, w) = (pg.x, pg.w);
    let cfg = &pg.sn.cfg;
    let p = scale(pg.s);
    let (search_status, search_failed, results) = (pg.search_status, pg.search_failed, pg.results);
    // город: поле ввода + «Найти» + найденные варианты
    let cur = if cfg.weather_city.is_empty() {
        tr("Город не выбран — найдите его ниже").to_string()
    } else {
        if crate::i18n::en() {
            format!("Now: {}", cfg.weather_city)
        } else {
            format!("Сейчас: {}", cfg.weather_city)
        }
    };
    let mut edit_at: Option<RECT> = None;
    y = c.card(x, y, w, |c, x, y, w| {
        let mut y = c.head(x, y, w, tr("Город"), &cur);
        let ih = p(40.0);
        let bw_ = c.text_w(tr("Найти"), F::Body) + p(40.0) + p(26.0);
        let iw = (w - bw_ - p(8.0)).min(p(420.0));
        c.fill_rr(x, y, iw, ih, ih / 2.0, bg());
        // рамка поля — единственное, по чему его видно, пока оно пустое: цвет заметный, а не как у украшений
        c.stroke_rr(x + 0.5, y + 0.5, iw - 1.0, ih - 1.0, ih / 2.0, field_border(), 1.0);
        c.icon(Ic::Search, x + p(14.0), y + (ih - p(18.0)) / 2.0, p(18.0), argb_of(t_sec()), bg());
        // для клавиатуры поле — вся нарисованная рамка, даже когда она за краем окна
        c.focus_only(x, y, iw, ih, CITY_EDIT);
        // само поле Windows ставим внутрь нарисованной рамки (после кадра)
        let fh = p(22.0);
        if !c.dry && c.visible(y, ih) {
            edit_at = Some(RECT {
                left: (x + p(40.0)) as i32,
                top: (y + (ih - fh) / 2.0) as i32,
                right: (x + iw - p(16.0)) as i32,
                bottom: (y + (ih + fh) / 2.0) as i32,
            });
        }
        c.btn(
            x + iw + p(8.0),
            y + (ih - p(38.0)) / 2.0,
            tr("Найти"),
            CITY_SEARCH,
            1,
            Some(Ic::Search),
        );
        y += ih + p(8.0);
        c.text(
            x + p(4.0),
            y,
            w,
            p(20.0),
            tr("Напишите город на русском или английском и нажмите Enter"),
            F::Small,
            t_sec(),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        y += p(22.0);
        if !search_status.is_empty() {
            y += p(6.0);
            // «не удалось найти» — цветом ошибки и без обрезки: причина (нет сети и т. п.) в конце строки
            let col = if search_failed { t_error() } else { t_main() };
            y += c.message(x, y, w, p(22.0), p(66.0), search_status, F::Body, col) + p(6.0);
        }
        if !results.is_empty() {
            // не больше десяти: столько номеров отведено городам (дальше идут чужие номера). Сервер
            // и так отдаёт шесть, но его ответу на слово не верим
            let items: Vec<_> = results
                .iter()
                .take(10)
                .enumerate()
                .map(|(i, r)| (r.label(), CITY_PICK + i, false))
                .collect();
            y = c.chips(x, y, w, &items);
        }
        y
    });
    pg.edit_rect = edit_at;
    y
}

/// Карточка с текущей погодой и кнопкой «Обновить»; возвращает y под ней.
fn now_card(c: &mut Ctx, pg: &Page, mut y: f32) -> f32 {
    let (x, w, sn) = (pg.x, pg.w, pg.sn);
    let cfg = &sn.cfg;
    let p = scale(pg.s);
    // текущая погода
    let now_text = match &sn.weather {
        Some(wd) => format!("{}  ·  {}", weather::deg(wd.temp), weather::describe(wd.code, crate::i18n::en())),
        None if sn.weather_busy => tr("Загружаю…").to_string(),
        None if cfg.weather_city.is_empty() => tr("Сначала выберите город").to_string(),
        None => tr("Нет данных").to_string(),
    };
    let upd = match &sn.weather {
        Some(wd) => {
            if crate::i18n::en() {
                format!("updated at {:02}:{:02}", wd.fetched.0, wd.fetched.1)
            } else {
                format!("обновлено в {:02}:{:02}", wd.fetched.0, wd.fetched.1)
            }
        }
        None => String::new(),
    };
    y = c.card(x, y, w, |c, x, y, w| {
        let rb = c.text_w(tr("Обновить"), F::Body) + p(40.0) + p(26.0);
        c.icon(Ic::Cloud, x, y + p(4.0), p(28.0), argb_of(t_main()), card());
        c.text(
            x + p(40.0),
            y,
            w - rb - p(48.0),
            p(22.0),
            &now_text,
            F::H2,
            t_main(),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        c.text(
            x + p(40.0),
            y + p(22.0),
            w - rb - p(48.0),
            p(18.0),
            &upd,
            F::Small,
            t_sec(),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        if !cfg.weather_city.is_empty() {
            c.btn(x + w - rb, y, tr("Обновить"), Command::WeatherRefresh.id(), 0, Some(Ic::Refresh));
        }
        let mut y = y + p(40.0);
        if !sn.weather_status.is_empty() {
            let msg = if crate::i18n::en() {
                format!("Error: {}", sn.weather_status)
            } else {
                format!("Ошибка: {}", sn.weather_status)
            };
            // длинную причину не обрезаем, а переносим (до трёх строк)
            y += c.message(x, y + p(6.0), w, p(20.0), p(60.0), &msg, F::Small, t_error()) + p(8.0);
        }
        y
    });
    y
}
