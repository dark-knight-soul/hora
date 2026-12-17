// Общее для всех разделов окна: что раздел получает на вход, заголовок и выбор раздела по номеру.
use super::anim::ease_out;
use super::draw::Ctx;
use super::theme::{t_main, t_sec};
use super::{page_clock, page_live, page_misc, page_monitors, page_topics, page_wallpaper, page_weather};
use super::{Img, Snap, Thumbs, F, PAGES, PAGE_HINTS, P_LIVE, P_MONITORS, P_WEATHER};
use crate::i18n::tr;
use crate::weather;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{DT_LEFT, DT_SINGLELINE, DT_VCENTER};

/// Всё, что нужно разделу, кроме кисти: место колонки, данные программы и то из состояния окна,
/// что разделы читают или меняют.
pub(super) struct Page<'a> {
    pub(super) x: f32,      // левый край колонки содержимого
    pub(super) w: f32,      // её ширина
    pub(super) s: f32,      // масштаб окна (DPI / 96)
    pub(super) scroll: f32, // на сколько содержимое прокручено
    pub(super) sn: &'a Snap,
    pub(super) thumbs: &'a mut Thumbs,
    pub(super) preview_img: Option<&'a Img>, // готовый предпросмотр часов (если раздел его показывает)
    pub(super) prev_w: f32,
    pub(super) prev_h: f32,
    pub(super) search_status: &'a str, // поиск города: что сказать под полем ввода
    pub(super) search_failed: bool,    // и это сообщение об ошибке
    pub(super) results: &'a [weather::City],
    pub(super) edit_rect: Option<RECT>, // куда встать полю ввода города (заполняет раздел «Погода»)
}

impl Page<'_> {
    /// Предпросмотр часов — для «Часов», «Оформления» и «Погоды»; возвращает y под ним.
    pub(super) fn preview(&self, c: &mut Ctx, y: f32) -> f32 {
        let (x, prev_w, prev_h) = (self.x, self.prev_w, self.prev_h);
        let p = scale(self.s);
        if let Some(img) = self.preview_img {
            c.image(img, x, y, prev_w, prev_h, p(16.0));
        }
        y + prev_h + p(14.0)
    }
}

/// Перевод размеров из макета (при 100 %) в точки окна: p(18.0) — это 18 точек при масштабе 100 %.
pub(super) fn scale(s: f32) -> impl Fn(f32) -> f32 + Copy {
    move |v| v * s
}

/// На сколько точек содержимое раздела сдвинуто вверх в кадре: прокрутка минус «въезд» раздела
/// после переключения (page_t от 0 до 1; в начале раздел стоит на 18 точек ниже своего места).
pub(super) fn shift(scroll: f32, page_t: f32, s: f32) -> f32 {
    (scroll - (1.0 - ease_out(page_t)) * 18.0 * s).round()
}

/// Рисует заголовок и содержимое раздела `page`; возвращает полную высоту содержимого (для прокрутки).
/// page_t — насколько раздел уже «въехал» после переключения (0..1).
pub(super) fn draw(c: &mut Ctx, pg: &mut Page, page: usize, page_t: f32) -> f32 {
    let (x, w) = (pg.x, pg.w);
    let p = scale(pg.s);
    let shift = shift(pg.scroll, page_t, pg.s);
    let mut y = p(28.0) - shift;
    // заголовок раздела и подсказка под ним
    c.text(
        x,
        y,
        w,
        p(36.0),
        tr(PAGES[page]),
        F::Title,
        t_main(),
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    y += p(36.0);
    c.text(
        x,
        y,
        w,
        p(20.0),
        tr(PAGE_HINTS[page]),
        F::Small,
        t_sec(),
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    y += p(34.0);
    match page {
        0 => page_wallpaper::draw(c, pg, y),
        1 => page_topics::draw(c, pg, y),
        2 => page_clock::draw_clock(c, pg, y),
        3 => page_clock::draw_look(c, pg, y),
        P_WEATHER => page_weather::draw(c, pg, y),
        P_LIVE => page_live::draw(c, pg, y),
        P_MONITORS => page_monitors::draw(c, pg, y),
        _ => page_misc::draw(c, pg, y),
    }
}

#[cfg(test)]
mod tests {
    use super::super::draw::testkit::Canvas;
    use super::super::focus::{self, Act, Key, Stop};
    use super::super::{UpdateView, CITY_EDIT, CITY_PICK, CITY_SEARCH, NAV, SLIDER_PLATE};
    use super::*;
    use crate::config::{Backdrop, Config};
    use crate::menu::Command;

    /// Данные программы «только что установили»: настройки по умолчанию, ничего не скачано.
    /// Папка с фонами не существует — миниатюр нет, диск тест не трогает.
    fn snap() -> Snap {
        Snap {
            update: UpdateView {
                text: String::new(),
                available: None,
                busy: false,
                failed: false,
            },
            videos: Vec::new(),
            videos_total: 0,
            live: crate::live::Health::Waiting,
            fav_count: 0,
            ban_count: 0,
            cur_fav: false,
            can_undo: false,
            hotkeys_ok: [true; 4],
            mon_favs: Vec::new(),
            per_mon: false,
            weather: None,
            weather_status: String::new(),
            weather_busy: false,
            cfg: Config::default(),
            status: String::new(),
            status_failed: false,
            current: Vec::new(),
            last_change: 0,
            cache: std::env::temp_dir().join(format!("hora-ui-pages-{}-no-such-dir", std::process::id())),
            autostart: false,
        }
    }

    /// Что получилось после рисования раздела.
    struct Drawn {
        height: f32,
        hits: Vec<(RECT, usize)>,
        stops: Vec<Stop>,
        texts: usize,
        edit: Option<RECT>,
        track: Option<(f32, f32)>,
    }

    impl Drawn {
        fn count(&self, id: usize) -> usize {
            self.hits.iter().filter(|h| h.1 == id).count()
        }
    }

    /// Поиск города: что написано под полем и что найдено.
    #[derive(Default)]
    struct Search<'a> {
        status: &'a str,
        results: &'a [weather::City],
    }

    /// Рисует раздел на холсте так же, как окно шириной 960 при масштабе 100 %.
    fn draw_page(cv: &Canvas, sn: &Snap, page: usize, scroll: f32, page_t: f32, search: &Search) -> Drawn {
        let mut thumbs: Thumbs = Vec::new();
        let mut c = cv.ctx();
        let mut pg = Page {
            x: 252.0,
            w: 676.0,
            s: 1.0,
            scroll,
            sn,
            thumbs: &mut thumbs,
            preview_img: None,
            prev_w: 640.0,
            prev_h: 360.0,
            search_status: search.status,
            search_failed: false,
            results: search.results,
            edit_rect: None,
        };
        let height = draw(&mut c, &mut pg, page, page_t);
        Drawn {
            height,
            hits: std::mem::take(&mut c.hits),
            stops: std::mem::take(&mut c.stops),
            texts: c.texts.len(),
            edit: pg.edit_rect,
            track: c.slider_track,
        }
    }

    fn city(name: &str) -> weather::City {
        weather::City {
            name: name.into(),
            region: String::new(),
            country: "Country".into(),
            lat: 1.0,
            lon: 2.0,
        }
    }

    #[test]
    fn every_section_draws_with_default_settings() {
        // холст выше любого раздела: всё содержимое «видно», ничего не пропускается
        let cv = Canvas::new(960, 2400);
        let sn = snap();
        for page in 0..PAGES.len() {
            cv.clear();
            let d = draw_page(&cv, &sn, page, 0.0, 1.0, &Search::default());
            assert!(
                d.height.is_finite() && d.height > 98.0 && d.height < 2400.0,
                "раздел {page}: высота {}",
                d.height
            );
            assert!(d.texts >= 3, "раздел {page}: заголовок, подсказка и хоть что-то ещё");
            // в «Мониторах» при одном мониторе выбирать нечего — там только схема и пояснение
            assert!(!d.hits.is_empty() || page == P_MONITORS, "раздел {page}: есть что нажать");
            assert!(cv.painted() > 1000, "раздел {page}: что-то нарисовано");
            for (r, id) in &d.hits {
                assert!(*id != 0 && *id < NAV, "раздел {page}: номер {id} не похож на команду");
                assert!(r.right > r.left && r.bottom > r.top, "раздел {page}: пустая область у номера {id}");
                assert!(
                    r.left >= 252 && r.right <= 252 + 676,
                    "раздел {page}: область номера {id} вылезла из колонки"
                );
            }
            // точка запаса с каждой стороны: сглаженный край фигуры GDI+ задевает соседнюю точку
            assert_eq!(
                cv.painted_outside(251, 0, 252 + 677, 2400),
                0,
                "раздел {page}: рисунок вылез из колонки"
            );
        }
    }

    #[test]
    fn content_height_does_not_depend_on_scroll() {
        let cv = Canvas::new(960, 2400);
        let sn = snap();
        for page in 0..PAGES.len() {
            let top = draw_page(&cv, &sn, page, 0.0, 1.0, &Search::default());
            let scrolled = draw_page(&cv, &sn, page, 120.0, 1.0, &Search::default());
            assert!(
                (top.height - scrolled.height).abs() < 0.01,
                "раздел {page}: {} и {}",
                top.height,
                scrolled.height
            );
            // а само содержимое уехало вверх ровно на прокрутку
            if let (Some(a), Some(b)) = (top.hits.last(), scrolled.hits.last()) {
                assert_eq!(a.1, b.1, "раздел {page}: порядок областей тот же");
                assert_eq!(a.0.top - 120, b.0.top, "раздел {page}");
            }
        }
    }

    #[test]
    fn section_slides_in_from_below() {
        let cv = Canvas::new(960, 2400);
        let sn = snap();
        for page in 0..PAGES.len() {
            let start = draw_page(&cv, &sn, page, 0.0, 0.0, &Search::default());
            let done = draw_page(&cv, &sn, page, 0.0, 1.0, &Search::default());
            // в начале анимации раздел стоит на 18 точек ниже своего места
            assert_eq!(start.hits.len(), done.hits.len());
            if let (Some(a), Some(b)) = (start.hits.first(), done.hits.first()) {
                assert_eq!(a.0.top, b.0.top + 18, "раздел {page}");
            }
            // сдвиг входит и в высоту: пока раздел въезжает, он на те же 18 точек «длиннее»
            assert_eq!(start.height, done.height + 18.0, "раздел {page}");
        }
    }

    #[test]
    fn backdrop_slider_appears_only_with_the_backdrop() {
        let cv = Canvas::new(960, 2400);
        let mut sn = snap();
        assert_eq!(sn.cfg.backdrop, Backdrop::Off);
        for page in 0..PAGES.len() {
            let d = draw_page(&cv, &sn, page, 0.0, 1.0, &Search::default());
            assert_eq!(
                (d.count(SLIDER_PLATE), d.track),
                (0, None),
                "раздел {page}: подложка выключена — ползунка нет"
            );
        }
        sn.cfg.backdrop = Backdrop::On;
        for page in 0..PAGES.len() {
            let d = draw_page(&cv, &sn, page, 0.0, 1.0, &Search::default());
            let expect = (page == 3) as usize; // «Оформление»
            assert_eq!(d.count(SLIDER_PLATE), expect, "раздел {page}");
            assert_eq!(d.track.is_some(), page == 3, "раздел {page}");
        }
        // дорожка лежит внутри карточки: поля по 18 от колонки и по радиусу ручки (10) с каждой стороны
        let d = draw_page(&cv, &sn, 3, 0.0, 1.0, &Search::default());
        assert_eq!(d.track, Some((252.0 + 18.0 + 10.0, 676.0 - 36.0 - 20.0)));
    }

    #[test]
    fn weather_section_places_the_city_field_and_search_results() {
        let cv = Canvas::new(960, 2400);
        let sn = snap();
        for page in 0..PAGES.len() {
            let d = draw_page(&cv, &sn, page, 0.0, 1.0, &Search::default());
            assert_eq!(
                d.edit.is_some(),
                page == P_WEATHER,
                "раздел {page}: поле ввода города есть только в «Погоде»"
            );
            assert_eq!(d.count(CITY_SEARCH), (page == P_WEATHER) as usize, "раздел {page}");
            assert_eq!(
                d.hits.iter().filter(|h| (CITY_PICK..CITY_PICK + 10).contains(&h.1)).count(),
                0,
                "раздел {page}"
            );
        }
        let empty = draw_page(&cv, &sn, P_WEATHER, 0.0, 1.0, &Search::default());
        let edit = empty.edit.unwrap();
        // поле стоит внутри нарисованной рамки: после значка лупы (40 от края карточки), высотой 22
        assert_eq!(edit.left, 252 + 18 + 40);
        assert_eq!(edit.bottom - edit.top, 22);
        assert!(edit.right > edit.left + 100 && edit.right < 252 + 676);

        // нашлись два города: под полем строка состояния и две «таблетки» с номерами по порядку
        let found = [city("Alpha"), city("Beta")];
        let d = draw_page(
            &cv,
            &sn,
            P_WEATHER,
            0.0,
            1.0,
            &Search {
                status: "Found: 2",
                results: &found,
            },
        );
        assert_eq!((d.count(CITY_PICK), d.count(CITY_PICK + 1), d.count(CITY_PICK + 2)), (1, 1, 0));
        assert_eq!(d.texts, empty.texts + 3, "строка состояния и две подписи городов");
        // строка состояния (6 + 28) и ряд «таблеток» (32) раздвигают карточку
        assert_eq!(d.height, empty.height + 34.0 + 32.0);
    }

    #[test]
    fn section_out_of_view_keeps_its_height_and_hides_the_city_field() {
        // окно высотой 100: почти всё содержимое ниже края
        let cv = Canvas::new(960, 100);
        let tall = Canvas::new(960, 2400);
        let sn = snap();
        for page in 0..PAGES.len() {
            let small = draw_page(&cv, &sn, page, 0.0, 1.0, &Search::default());
            let full = draw_page(&tall, &sn, page, 0.0, 1.0, &Search::default());
            assert_eq!(
                small.height, full.height,
                "раздел {page}: высота для прокрутки от размера окна не зависит"
            );
            assert!(
                small.hits.len() < full.hits.len() || full.hits.is_empty(),
                "раздел {page}: по невидимому нажать нельзя"
            );
        }
        let d = draw_page(&cv, &sn, P_WEATHER, 0.0, 1.0, &Search::default());
        assert!(d.edit.is_none(), "поле ввода за краем окна прячется");
    }

    #[test]
    fn per_monitor_buttons_send_per_monitor_commands() {
        let cv = Canvas::new(960, 2400);
        let mut sn = snap();
        let d = draw_page(&cv, &sn, 0, 0.0, 1.0, &Search::default());
        assert_eq!(
            (d.count(Command::FavMon(0).id()), d.count(Command::BanMon(0).id())),
            (0, 0),
            "обои одни на все мониторы — кнопок на миниатюре нет"
        );

        sn.per_mon = true;
        sn.mon_favs = vec![true];
        let d = draw_page(&cv, &sn, 0, 0.0, 1.0, &Search::default());
        assert_eq!(
            (d.count(Command::FavMon(0).id()), d.count(Command::BanMon(0).id())),
            (1, 1),
            "у миниатюры первого монитора — «♥» и «не показывать»"
        );
        // эти номера уходят в общий разбор команд; раньше «♥» первого монитора совпадал с номером
        // ползунка подложки, и окно принимало нажатие за начало перетаскивания
        assert_eq!(d.count(SLIDER_PLATE), 0);
        // кружки по 30 точек в правом нижнем углу миниатюры, «♥» левее
        let fav = d.hits.iter().find(|h| h.1 == Command::FavMon(0).id()).unwrap().0;
        let ban = d.hits.iter().find(|h| h.1 == Command::BanMon(0).id()).unwrap().0;
        assert_eq!((fav.right - fav.left, fav.bottom - fav.top), (30, 30));
        assert_eq!((fav.top, ban.left - fav.right), (ban.top, 6));
    }

    /// Данные «всего побольше»: подложка с ползунком, расписание тем, кнопки на миниатюре, найденные
    /// видео, доступное обновление и что вернуть из скрытых — на экране максимум элементов.
    fn rich_snap() -> Snap {
        let mut sn = snap();
        sn.cfg.backdrop = Backdrop::On;
        sn.cfg.schedule = true;
        sn.cfg.weather_city = "Alpha".into();
        sn.per_mon = true;
        sn.mon_favs = vec![true];
        sn.can_undo = true;
        sn.videos = vec![("One".into(), true, false), ("Two".into(), false, true)];
        sn.videos_total = 2;
        sn.update.text = "Update".into();
        sn.update.available = Some("9.9.9".into());
        sn
    }

    fn same(a: &RECT, b: &RECT) -> bool {
        (a.left, a.top, a.right, a.bottom) == (b.left, b.top, b.right, b.bottom)
    }

    #[test]
    fn keyboard_stops_cover_everything_clickable_and_what_is_out_of_view() {
        let tall = Canvas::new(960, 2400);
        let small = Canvas::new(960, 100);
        let found = [city("Alpha"), city("Beta")];
        let search = Search {
            status: "Found",
            results: &found,
        };
        for sn in [snap(), rich_snap()] {
            for page in 0..PAGES.len() {
                let full = draw_page(&tall, &sn, page, 0.0, 1.0, &search);
                // всё, что нажимается мышью, доступно и клавиатуре — та же область, тот же номер
                for (r, id) in &full.hits {
                    assert!(
                        full.stops.iter().any(|s| s.id == *id && same(&s.r, r)),
                        "раздел {page}: у области {id} нет остановки фокуса"
                    );
                }
                // сверх того — только поле города: мышь в нём ловит сама Windows
                let extra: Vec<usize> = full
                    .stops
                    .iter()
                    .filter(|s| !full.hits.iter().any(|h| h.1 == s.id))
                    .map(|s| s.id)
                    .collect();
                assert_eq!(extra, if page == P_WEATHER { vec![CITY_EDIT] } else { vec![] }, "раздел {page}");
                // фокус помнит номер элемента — значит, номера в разделе не повторяются
                for (i, a) in full.stops.iter().enumerate() {
                    assert!(
                        full.stops[i + 1..].iter().all(|b| b.id != a.id),
                        "раздел {page}: номер {} встречается дважды",
                        a.id
                    );
                    assert!(a.id != 0 && !a.pinned, "раздел {page}: содержимое прокручивается");
                }
                // в низком окне мышью почти ничего не нажать, а остановки те же и на тех же местах:
                // Tab дойдёт до любого элемента, окно прокрутится само
                let low = draw_page(&small, &sn, page, 0.0, 1.0, &search);
                assert_eq!(low.stops.len(), full.stops.len(), "раздел {page}");
                for (a, b) in low.stops.iter().zip(&full.stops) {
                    assert!(a.id == b.id && same(&a.r, &b.r), "раздел {page}: остановка {}", a.id);
                    assert_eq!((a.group, a.grid, a.on), (b.group, b.grid, b.on), "раздел {page}");
                }
                assert!(low.hits.len() < full.hits.len() || full.hits.is_empty(), "раздел {page}");
            }
        }
    }

    #[test]
    fn every_element_of_every_section_is_reachable_from_the_keyboard() {
        let tall = Canvas::new(960, 2400);
        let found = [city("Alpha"), city("Beta")];
        let search = Search {
            status: "Found",
            results: &found,
        };
        let sn = rich_snap();
        for page in 0..PAGES.len() {
            let stops = draw_page(&tall, &sn, page, 0.0, 1.0, &search).stops;
            if stops.is_empty() {
                continue; // «Мониторы» при одном мониторе: нажимать нечего
            }
            // Tab обходит остановки по кругу и возвращается к первой
            let mut tabs: Vec<usize> = Vec::new();
            let mut at = 0;
            loop {
                let Act::Focus(id) = focus::on_key(&stops, at, Key::Tab, page, 0) else {
                    panic!("раздел {page}: Tab никуда не привёл с элемента {at}")
                };
                if tabs.first() == Some(&id) {
                    break;
                }
                assert!(tabs.len() < stops.len(), "раздел {page}: Tab ходит кругами мимо начала: {tabs:?}");
                tabs.push(id);
                at = id;
            }
            // Shift+Tab — тот же круг в обратную сторону
            let mut back: Vec<usize> = Vec::new();
            for _ in 0..tabs.len() {
                let Act::Focus(id) = focus::on_key(&stops, at, Key::BackTab, page, 0) else {
                    panic!("раздел {page}: Shift+Tab никуда не привёл с элемента {at}")
                };
                back.push(id);
                at = id;
            }
            back.reverse();
            back.rotate_left(1);
            assert_eq!(back, tabs, "раздел {page}");
            // от остановок Tab стрелками, Home и End дотягиваемся до всех вариантов групп
            let mut seen: Vec<usize> = Vec::new();
            let mut todo = tabs.clone();
            while let Some(id) = todo.pop() {
                if seen.contains(&id) {
                    continue;
                }
                seen.push(id);
                for k in [Key::Left, Key::Right, Key::Up, Key::Down, Key::Home, Key::End] {
                    if let Act::Focus(to) = focus::on_key(&stops, id, k, page, 0) {
                        todo.push(to);
                    }
                }
            }
            let mut all: Vec<usize> = stops.iter().map(|s| s.id).collect();
            all.sort();
            seen.sort();
            assert_eq!(seen, all, "раздел {page}: до каждого элемента можно дойти");
            // порядок обхода — сверху вниз: каждая следующая остановка Tab не выше предыдущей
            let top = |id: usize| stops.iter().find(|s| s.id == id).unwrap().r.top;
            for pair in tabs.windows(2) {
                assert!(
                    top(pair[1]) + 40 > top(pair[0]),
                    "раздел {page}: после {} Tab прыгнул вверх, на {}",
                    pair[0],
                    pair[1]
                );
            }
        }
    }

    #[test]
    fn groups_are_single_tab_stops_entered_at_the_chosen_option() {
        let tall = Canvas::new(960, 2400);
        let sn = rich_snap();
        // «Оформление»: кружки цветов, подложка, ползунок, непрозрачность, размер, сетка положений, шрифты
        let look = draw_page(&tall, &sn, 3, 0.0, 1.0, &Search::default()).stops;
        let cells: Vec<&Stop> = look
            .iter()
            .filter(|s| matches!(Command::from_id(s.id), Some(Command::Pos(_))))
            .collect();
        assert_eq!(cells.len(), 9);
        assert!(cells.iter().all(|s| s.grid && s.group == cells[0].group && s.group != 0));
        assert_eq!(cells.iter().filter(|s| s.on).count(), 1, "выбрано одно положение");
        assert!(cells.iter().all(|s| s.rad == 9.0), "рамка фокуса повторяет скругление клетки");
        let slider = look.iter().find(|s| s.id == SLIDER_PLATE).expect("ползунок подложки");
        assert_eq!(slider.group, 0, "ползунок — сам по себе");
        // ряд «таблеток» подложки и ползунок под ним — соседние остановки Tab
        let on_chip = look
            .iter()
            .find(|s| matches!(Command::from_id(s.id), Some(Command::Backdrop(_))) && s.on)
            .unwrap();
        assert_eq!(focus::on_key(&look, on_chip.id, Key::Tab, 3, 0), Act::Focus(SLIDER_PLATE));
        assert_eq!(focus::on_key(&look, SLIDER_PLATE, Key::BackTab, 3, 0), Act::Focus(on_chip.id));
        // групп в разделе больше одной, и у каждой свой номер
        let mut groups: Vec<u32> = look.iter().map(|s| s.group).filter(|g| *g != 0).collect();
        groups.dedup();
        let n = groups.len();
        groups.sort();
        groups.dedup();
        assert!(n >= 6 && groups.len() == n, "группы идут подряд и не смешиваются: {n}");

        // «Обои»: кнопки на миниатюре нарисованы последними, а Tab начинает с них — они выше всех
        let walls = draw_page(&tall, &sn, 0, 0.0, 1.0, &Search::default()).stops;
        assert_eq!(
            walls.last().unwrap().id,
            Command::BanMon(0).id(),
            "в списке кнопки миниатюры — последние"
        );
        let order = focus::walk_order(&walls);
        assert_eq!(order[..3], [Command::FavMon(0).id(), Command::BanMon(0).id(), Command::Next.id()]);
        assert_eq!(focus::on_key(&walls, 0, Key::Tab, 0, 0), Act::Focus(Command::FavMon(0).id()));
    }

    #[test]
    fn city_field_is_a_keyboard_stop_between_the_toggle_and_the_search_button() {
        let tall = Canvas::new(960, 2400);
        let sn = rich_snap();
        let found = [city("Alpha"), city("Beta")];
        let search = Search {
            status: "Found",
            results: &found,
        };
        let d = draw_page(&tall, &sn, P_WEATHER, 0.0, 1.0, &search);
        let field = d.stops.iter().find(|s| s.id == CITY_EDIT).expect("поле города");
        let edit = d.edit.unwrap();
        // остановка — вся нарисованная рамка поля; настоящее поле Windows стоит внутри неё
        assert!(field.r.left < edit.left && field.r.right > edit.right);
        assert!(field.r.top < edit.top && field.r.bottom > edit.bottom);
        assert_eq!(field.r.bottom - field.r.top, 40);
        let key = |from: usize, k: Key| focus::on_key(&d.stops, from, k, P_WEATHER, 0);
        assert_eq!(key(Command::WeatherOn.id(), Key::Tab), Act::Focus(CITY_EDIT));
        assert_eq!(key(CITY_EDIT, Key::Tab), Act::Focus(CITY_SEARCH));
        assert_eq!(key(CITY_SEARCH, Key::Tab), Act::Focus(CITY_PICK), "дальше — найденные города");
        assert_eq!(key(CITY_PICK, Key::Right), Act::Focus(CITY_PICK + 1));
        assert_eq!(key(CITY_PICK + 1, Key::Press), Act::Press(CITY_PICK + 1));
        assert_eq!(key(CITY_PICK + 1, Key::Tab), Act::Focus(Command::WeatherRefresh.id()));
        assert_eq!(
            key(CITY_EDIT, Key::Down),
            Act::Focus(CITY_PICK),
            "из поля вниз — к найденным городам"
        );
        assert_eq!(key(CITY_PICK, Key::Up), Act::Focus(CITY_EDIT));
        // поле за краем окна: настоящее поле спрятано, а остановка есть — до него можно дойти по Tab
        let low = Canvas::new(960, 100);
        let d = draw_page(&low, &sn, P_WEATHER, 0.0, 1.0, &search);
        assert!(d.edit.is_none());
        assert!(d.stops.iter().any(|s| s.id == CITY_EDIT));
    }

    #[test]
    fn focus_moves_to_a_neighbour_when_its_element_disappears() {
        let tall = Canvas::new(960, 2400);
        let mut sn = rich_snap();
        // «Вернуть последние скрытые» нажали — кнопки больше нет: фокус переходит на кнопку над ней
        let before = draw_page(&tall, &sn, 0, 0.0, 1.0, &Search::default()).stops;
        sn.can_undo = false;
        let after = draw_page(&tall, &sn, 0, 0.0, 1.0, &Search::default()).stops;
        assert!(after.iter().all(|s| s.id != Command::BanUndo.id()));
        let was = focus::was_at(&before, Command::BanUndo.id(), 0);
        assert_eq!(focus::resolve(&after, Command::BanUndo.id(), was, NAV), Command::FavDir.id());
        // остальные элементы на месте (хоть и сдвинулись) — фокус на них остаётся
        for s in &after {
            assert_eq!(focus::resolve(&after, s.id, focus::was_at(&before, s.id, 0), NAV), s.id);
        }

        // подложку выключили (например, из меню в трее) — ползунка не стало, карточка стала ниже,
        // и на его место поднялось то, что было под ним: фокус — на том, что теперь на этом месте
        let before = draw_page(&tall, &sn, 3, 0.0, 1.0, &Search::default()).stops;
        let was = focus::was_at(&before, SLIDER_PLATE, 0).unwrap();
        sn.cfg.backdrop = Backdrop::Off;
        let after = draw_page(&tall, &sn, 3, 0.0, 1.0, &Search::default()).stops;
        let near = |stops: &[Stop], to: usize, place: &RECT| {
            let r = stops.iter().find(|s| s.id == to).expect("фокус на существующем элементе").r;
            r.top < place.bottom + 40 && r.bottom > place.top - 40
        };
        let to = focus::resolve(&after, SLIDER_PLATE, Some(was), NAV + 3);
        assert!(near(&after, to, &was.0), "фокус ушёл далеко от прежнего места: на {to}");
        assert!(to < NAV, "и остался в содержимом, а не ушёл в боковое меню");

        // то же, когда окно за это время прокрутили: прежнее место пересчитывается в новый кадр
        let scrolled = draw_page(&tall, &sn, 3, 150.0, 1.0, &Search::default()).stops;
        let was_now = focus::was_at(&before, SLIDER_PLATE, 150).unwrap();
        assert_eq!(was_now.0.top, was.0.top - 150);
        assert_eq!(
            focus::resolve(&scrolled, SLIDER_PLATE, Some(was_now), NAV + 3),
            to,
            "тот же элемент"
        );
    }
}
