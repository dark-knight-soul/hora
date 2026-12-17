// Тесты кадров окна настроек: рисуем окно на холсте в памяти и проверяем, что и где нарисовано.
use super::super::draw::testkit::Canvas;
use super::super::theme::{focus_ring, set_palette, Palette};
use super::super::{UpdateView, CITY_EDIT, SLIDER_PLATE};
use super::*;

#[test]
fn layout_of_the_default_window() {
    let l = layout(960, 1.0);
    assert_eq!((l.side, l.cwid, l.cx0), (220.0, 676.0, 252.0));
    assert_eq!((l.prev_w, l.prev_h), (640.0, 360.0), "предпросмотр 16:9 и не шире 640");
}

#[test]
fn wide_window_keeps_the_column_narrow_and_centered() {
    let l = layout(1920, 1.0);
    assert_eq!(l.cwid, 900.0, "колонка не шире 900");
    assert_eq!(l.cx0, 620.0);
    // поля слева и справа от колонки одинаковые
    assert_eq!(l.cx0 - l.side, 1920.0 - (l.cx0 + l.cwid));
    assert_eq!(l.prev_w, 640.0);
}

#[test]
fn narrow_window_shrinks_the_column_and_the_preview() {
    let l = layout(600, 1.0);
    assert_eq!((l.cwid, l.cx0), (316.0, 252.0));
    assert_eq!((l.prev_w, l.prev_h), (316.0, 177.75));
}

#[test]
fn layout_scales_with_dpi() {
    let l = layout(1440, 1.5);
    assert_eq!((l.side, l.cwid, l.cx0), (330.0, 1014.0, 378.0));
    assert_eq!((l.prev_w, l.prev_h), (960.0, 540.0));
    // то же окно в полтора раза крупнее — те же пропорции
    let base = layout(960, 1.0);
    assert_eq!(l.cwid, base.cwid * 1.5);
    assert_eq!(l.cx0, base.cx0 * 1.5);
}

#[test]
fn no_scrollbar_when_everything_fits() {
    assert_eq!(scrollbar_at(600.0, 500.0, 0.0, 1.0), None);
    assert_eq!(scrollbar_at(600.0, 600.0, 0.0, 1.0), None);
    assert_eq!(scrollbar_at(600.0, 0.0, 0.0, 1.0), None);
    assert!(scrollbar_at(600.0, 600.5, 0.0, 1.0).is_some());
}

#[test]
fn scrollbar_size_and_position_follow_the_content() {
    // содержимого вдвое больше окна: ползунок — половина дорожки (дорожка = окно без полей по 8)
    assert_eq!(scrollbar_at(600.0, 1200.0, 0.0, 1.0), Some((8.0, 292.0)));
    assert_eq!(scrollbar_at(600.0, 1200.0, 300.0, 1.0), Some((154.0, 292.0)));
    assert_eq!(scrollbar_at(600.0, 1200.0, 600.0, 1.0), Some((300.0, 292.0)));
    // прокрутка «с запасом» (пружинит анимация) не выталкивает ползунок за дорожку
    assert_eq!(scrollbar_at(600.0, 1200.0, 900.0, 1.0), Some((300.0, 292.0)));
    assert_eq!(scrollbar_at(600.0, 1200.0, -50.0, 1.0), Some((8.0, 292.0)));
    // очень длинное содержимое: ползунок не мельче 40, внизу упирается в поле 8
    let (y, h) = scrollbar_at(600.0, 60000.0, 59400.0, 1.0).unwrap();
    assert_eq!(h, 40.0);
    assert_eq!(y + h, 592.0);
    // крупный масштаб: поля и наименьший ползунок растут вместе с ним
    assert_eq!(scrollbar_at(600.0, 60000.0, 0.0, 2.0), Some((16.0, 80.0)));
}

#[test]
fn sidebar_lists_every_section_top_to_bottom() {
    let cv = Canvas::new(240, 560);
    let mut c = cv.ctx();
    draw_sidebar(&mut c, 2, 220.0, 560.0);
    assert_eq!(c.hits.len(), PAGES.len(), "по одной области на раздел");
    for (i, (r, id)) in c.hits.iter().enumerate() {
        assert_eq!(*id, NAV + i);
        assert_eq!((r.left, r.right), (12, 208), "строка меню — во всю ширину боковой панели без полей");
        assert_eq!(r.top, 84 + i as i32 * 46);
        assert_eq!(r.bottom - r.top, 42);
    }
    // название программы, восемь разделов и строка про память
    assert_eq!(c.texts.len(), PAGES.len() + 2);
    // у выбранного раздела слева полоска цвета акцента
    set_palette(Palette::DARK);
    assert_eq!(cv.px(17, 84 + 2 * 46 + 21), accent() & 0x00FF_FFFF);
    assert_ne!(cv.px(17, 84 + 3 * 46 + 21), accent() & 0x00FF_FFFF, "у соседнего её нет");
}

#[test]
fn memory_pill_does_not_cover_the_menu_in_a_low_window() {
    // обычное окно: «таблетка» с памятью есть, её полоска запомнена для перерисовки по таймеру
    let cv = Canvas::new(960, 660);
    let mut c = cv.ctx();
    draw_sidebar(&mut c, 0, 220.0, 660.0);
    let pill = c.mem_pill.expect("в обычном окне цифра памяти видна");
    assert_eq!((pill.left, pill.top, pill.right, pill.bottom), (0, 612, 220, 640));
    assert_eq!(c.texts.len(), PAGES.len() + 2);
    let last_row_bottom = c.hits.last().unwrap().0.bottom;
    assert!(pill.top >= last_row_bottom, "и стоит ниже последней строки меню");
    drop(c);
    // самое низкое окно (480): строка «Прочее» кончается на 448, «таблетка» начиналась бы на 432
    let cv = Canvas::new(760, 480);
    let mut c = cv.ctx();
    draw_sidebar(&mut c, 0, 220.0, 480.0);
    assert!(c.mem_pill.is_none(), "места нет — цифру памяти не рисуем");
    assert_eq!(c.texts.len(), PAGES.len() + 1, "остались название программы и восемь разделов");
}

#[test]
fn high_contrast_separates_the_menu_and_fills_the_open_section() {
    use super::super::access::SysColors;
    let sys = SysColors::fake(true);
    set_palette(Palette::contrast(&sys));
    let cv = Canvas::new(960, 660);
    let mut c = cv.ctx();
    draw_sidebar(&mut c, 2, 220.0, 660.0);
    drop(c);
    let (window, text, sel) = (0x000000, 0xFFFFFF, 0x1AEBFF);
    // между меню и содержимым — черта цвета текста: фон у них теперь один
    assert_eq!(cv.px(219, 300), text);
    assert_eq!(cv.px(215, 300), window);
    // открытый раздел залит цветом выделения, остальные — фон окна в рамке цвета текста
    assert_eq!(cv.px(110, 84 + 2 * 46 + 4), sel);
    assert_eq!(cv.px(110, 84 + 3 * 46 + 4), window);
    assert_eq!(cv.px(110, 84 + 3 * 46), text, "верхняя линия рамки соседней строки");
    // в обычной теме ни черты, ни рамок нет
    set_palette(Palette::DARK);
    cv.clear();
    let mut c = cv.ctx();
    draw_sidebar(&mut c, 2, 220.0, 660.0);
    drop(c);
    assert_eq!(cv.px(219, 300), sidebar() & 0x00FF_FFFF);
    assert_eq!(cv.px(110, 84 + 3 * 46), sidebar() & 0x00FF_FFFF);
}

#[test]
fn snapshots_are_compared_by_everything_the_window_shows() {
    let base = snap();
    assert!(base.same_as(&snap()));
    // пришла ошибка смены обоев, погода, нашлось обновление, сменили настройку — данные другие
    let mut other = snap();
    other.status = "ошибка: нет сети".into();
    other.status_failed = true;
    assert!(!base.same_as(&other));
    let mut other = snap();
    other.weather_status = "нет сети".into();
    assert!(!base.same_as(&other));
    let mut other = snap();
    other.update.available = Some("9.9.9".into());
    assert!(!base.same_as(&other));
    let mut other = snap();
    other.cfg.paused = !other.cfg.paused;
    assert!(!base.same_as(&other));
    let mut other = snap();
    other.live = crate::live::Health::Running;
    assert!(!base.same_as(&other));
    // автозапуск и время прошлой смены обоев не в счёт: за ними окно следит отдельно
    // и перерисовывает только их места
    let mut other = snap();
    other.autostart = true;
    other.last_change = 12345;
    assert!(base.same_as(&other));
}

#[test]
fn memory_meter_reports_something_sane() {
    let tenths = memory_tenths();
    assert!(tenths > 5 && tenths < 163_840, "память процесса: {} МБ", memory_text(tenths));
}

#[test]
fn memory_is_shown_with_one_digit_after_the_point() {
    assert_eq!(memory_text(123), "12.3");
    assert_eq!(memory_text(120), "12.0");
    assert_eq!(memory_text(7), "0.7");
    assert_eq!(memory_text(10_004), "1000.4");
}

// ---------- кадр целиком и рамка фокуса ----------

/// Данные программы «только что установили» (как в тестах разделов): настроек по умолчанию
/// хватает, чтобы в кадре были переключатели, кнопки, ряды «таблеток» и боковое меню.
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
        cfg: crate::config::Config::default(),
        status: String::new(),
        status_failed: false,
        current: Vec::new(),
        last_change: 0,
        cache: std::env::temp_dir().join(format!("hora-ui-paint-{}-no-such-dir", std::process::id())),
        autostart: false,
    }
}

/// Что нарисовать в тестовом кадре.
struct Shot<'a> {
    sn: &'a Snap,
    page: usize,
    scroll: f32,
    ring: usize,
    thumbs: Thumbs,
    preview: Option<&'a Img>,
}

impl<'a> Shot<'a> {
    fn new(sn: &'a Snap, page: usize, ring: usize) -> Shot<'a> {
        Shot {
            sn,
            page,
            scroll: 0.0,
            ring,
            thumbs: Vec::new(),
            preview: None,
        }
    }
}

/// Рисует кадр на чистом холсте так же, как окно: фигуры, потом текст. Возвращает точки кадра,
/// остановки фокуса и высоту содержимого. Цифры занятой памяти внизу бокового меню закрашены:
/// они меняются от кадра к кадру сами по себе.
fn shoot(cv: &Canvas, shot: &mut Shot) -> (Vec<u32>, Vec<Stop>, f32) {
    cv.clear();
    let mut c = cv.ctx();
    let (content_h, _) = draw_frame(
        &mut c,
        Frame {
            cw: cv.w,
            ch: cv.h,
            page: shot.page,
            page_t: 1.0,
            scroll: shot.scroll,
            snap: Some(shot.sn),
            thumbs: &mut shot.thumbs,
            preview_img: shot.preview,
            search_status: "",
            search_failed: false,
            results: &[],
            ring: shot.ring,
        },
    );
    // SAFETY: cv.dc — живой контекст холста, тот же, что в c.hdc.
    unsafe { flush_texts(&mut c, cv.dc) };
    let stops = std::mem::take(&mut c.stops);
    drop(c);
    (without_memory(cv, cv.pixels()), stops, content_h)
}

/// Закрашивает «таблетку» с занятой памятью (левый нижний угол кадра).
fn without_memory(cv: &Canvas, mut px: Vec<u32>) -> Vec<u32> {
    for y in (cv.h - 56).max(0)..cv.h {
        for x in 0..220.min(cv.w) {
            px[(y * cv.w + x) as usize] = 0;
        }
    }
    px
}

/// Тот же кадр, собранный из частей по старинке — как окно рисовало его до появления клавиатуры:
/// фон, раздел, полоса прокрутки, боковое меню. Ни рамки, ни чего-то ещё сверху.
fn shoot_by_parts(cv: &Canvas, sn: &Snap, page: usize, scroll: f32) -> Vec<u32> {
    cv.clear();
    let (cw, ch) = (cv.w as f32, cv.h as f32);
    let l = layout(cv.w, 1.0);
    let mut thumbs: Thumbs = Vec::new();
    let mut c = cv.ctx();
    c.fill_rr(-10.0, -10.0, cw + 20.0, ch + 20.0, 0.0, bg());
    let mut pg = Page {
        x: l.cx0,
        w: l.cwid,
        s: 1.0,
        scroll,
        sn,
        thumbs: &mut thumbs,
        preview_img: None,
        prev_w: l.prev_w,
        prev_h: l.prev_h,
        search_status: "",
        search_failed: false,
        results: &[],
        edit_rect: None,
    };
    let content_h = pages::draw(&mut c, &mut pg, page, 1.0);
    if let Some((bar_y, bar_h)) = scrollbar_at(ch, content_h, scroll, 1.0) {
        c.fill_rr(cw - 10.0, bar_y, 4.0, bar_h, 2.0, scrollbar());
    }
    draw_sidebar(&mut c, page, l.side, ch);
    // SAFETY: cv.dc — живой контекст холста, тот же, что в c.hdc.
    unsafe { flush_texts(&mut c, cv.dc) };
    drop(c);
    without_memory(cv, cv.pixels())
}

/// Точки, которыми кадры отличаются: (x, y).
fn diff(cv: &Canvas, a: &[u32], b: &[u32]) -> Vec<(i32, i32)> {
    (0..a.len())
        .filter(|&i| a[i] != b[i])
        .map(|i| (i as i32 % cv.w, i as i32 / cv.w))
        .collect()
}

/// Яркость цвета 0xRRGGBB (0..255).
fn luma(c: u32) -> i32 {
    (((c >> 16) & 0xFF) * 299 + ((c >> 8) & 0xFF) * 587 + (c & 0xFF) * 114) as i32 / 1000
}

const P_WALLS: usize = 0; // «Обои»
const P_CLOCK: usize = 2; // «Часы»

#[test]
fn frame_without_the_focus_ring_is_exactly_the_old_frame() {
    let cv = Canvas::new(960, 660);
    let sn = snap();
    for light in [false, true] {
        set_palette(Palette::plain(light));
        for (page, scroll) in [(P_WALLS, 0.0), (P_CLOCK, 0.0), (P_WALLS, 180.0), (P_CLOCK, 240.0)] {
            let old = shoot_by_parts(&cv, &sn, page, scroll);
            let mut shot = Shot::new(&sn, page, 0);
            shot.scroll = scroll;
            let (plain, stops, _) = shoot(&cv, &mut shot);
            assert!(
                plain == old,
                "раздел {page}, светлая тема: {light}, прокрутка {scroll}: без рамки кадр отличается от прежнего"
            );
            // рамка вокруг элемента, которого в кадре нет, — тоже ничего не меняет
            shot.ring = 999;
            assert!(shoot(&cv, &mut shot).0 == old, "раздел {page}: несуществующий элемент");
            // как и вокруг элемента, который целиком за нижним краем окна
            let below = stops.iter().find(|s| s.r.top > cv.h + 20).expect("в разделе есть что-то ниже окна");
            shot.ring = below.id;
            assert!(shoot(&cv, &mut shot).0 == old, "раздел {page}: элемент {} за краем", below.id);
        }
    }
}

#[test]
fn focus_ring_changes_only_the_pixels_around_its_element() {
    let cv = Canvas::new(960, 660);
    let sn = snap();
    for light in [false, true] {
        set_palette(Palette::plain(light));
        let ring_color = focus_ring() & 0x00FF_FFFF;
        // переключатель, кнопка, «таблетка» из ряда и строка бокового меню
        let cases = [
            (P_WALLS, Command::Pause.id()),
            (P_WALLS, Command::Next.id()),
            (P_WALLS, Command::FavMix(0).id()),
            (P_WALLS, NAV + 3),
            (P_CLOCK, Command::ClockOn.id()),
            (P_CLOCK, Command::Style(0).id()),
            (P_CLOCK, NAV + P_CLOCK),
        ];
        for (page, id) in cases {
            let mut shot = Shot::new(&sn, page, 0);
            let (plain, stops, _) = shoot(&cv, &mut shot);
            let r = stops
                .iter()
                .find(|s| s.id == id)
                .unwrap_or_else(|| panic!("элемента {id} нет в разделе {page}"))
                .r;
            assert!(r.top > 8 && r.bottom < cv.h - 8, "элемент {id} целиком в окне");
            shot.ring = id;
            let (ringed, _, _) = shoot(&cv, &mut shot);
            let changed = diff(&cv, &plain, &ringed);
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            assert!(
                changed.len() as i32 > 2 * (w + h),
                "элемент {id}: рамка должна обходить его целиком, а изменилось точек: {}",
                changed.len()
            );
            for &(x, y) in &changed {
                // рамка стоит снаружи элемента, не дальше шести точек от его области…
                assert!(
                    x >= r.left - 6 && x < r.right + 6 && y >= r.top - 6 && y < r.bottom + 6,
                    "элемент {id}: точка {x},{y} изменилась далеко от области {},{}–{},{}",
                    r.left,
                    r.top,
                    r.right,
                    r.bottom
                );
                // …и сам элемент не закрывает (в углах область шире скруглённого элемента — их не считаем)
                let inside = x >= r.left + 6 && x < r.right - 6 && y >= r.top + 6 && y < r.bottom - 6;
                assert!(!inside, "элемент {id}: точка {x},{y} изменилась внутри элемента");
            }
            // слева от элемента, на высоте его середины, — линия цвета рамки, и она заметна на этом фоне
            let cy = (r.top + r.bottom) / 2;
            let row = |px: &[u32], x: i32| px[(cy * cv.w + x) as usize];
            let x = (r.left - 5..r.left).find(|&x| row(&ringed, x) == ring_color);
            let x = x.unwrap_or_else(|| panic!("элемент {id}: слева нет линии цвета рамки"));
            let contrast = (luma(ring_color) - luma(row(&plain, x))).abs();
            assert!(
                contrast > 150,
                "элемент {id}, светлая тема: {light}: рамка сливается с фоном ({contrast})"
            );
        }
    }
}

#[test]
fn focus_ring_follows_its_element_when_the_content_scrolls() {
    let cv = Canvas::new(960, 660);
    let sn = snap();
    let mut shot = Shot::new(&sn, P_WALLS, 0);
    let (_, stops, content_h) = shoot(&cv, &mut shot);
    // последний элемент раздела — ниже окна; прокручиваем к нему так же, как это делает окно
    let last = stops.iter().max_by_key(|s| s.r.bottom).unwrap();
    assert!(last.r.top > cv.h, "элемент {} ниже окна", last.id);
    let max = content_h - cv.h as f32;
    let scroll = focus::reveal(last.r.top as f32, last.r.bottom as f32, 0.0, 0.0, cv.h as f32, max, 16.0);
    assert!(scroll > 0.0 && scroll <= max);
    shot.scroll = scroll;
    let (plain, moved, _) = shoot(&cv, &mut shot);
    let r = moved.iter().find(|s| s.id == last.id).unwrap().r;
    assert_eq!(r.top, last.r.top - scroll as i32, "элемент уехал вверх ровно на прокрутку");
    assert!(r.top >= 16 && r.bottom <= cv.h - 16, "и теперь виден целиком, с полем от края");
    shot.ring = last.id;
    let changed = diff(&cv, &plain, &shoot(&cv, &mut shot).0);
    assert!(!changed.is_empty(), "рамка нарисована");
    assert!(changed
        .iter()
        .all(|&(x, y)| x >= r.left - 6 && x < r.right + 6 && y >= r.top - 6 && y < r.bottom + 6));
}

// ---------- крупный текст: раскладка не ломается ----------

/// Данные программы, при которых в разделах видно как можно больше: расписание, подложка,
/// город, видео, обновление, кнопки на миниатюрах — и сообщения об ошибках везде, где они бывают.
fn busy_snap() -> Snap {
    use crate::config::{Backdrop, LiveMode};
    let mut sn = snap();
    sn.cfg.backdrop = Backdrop::On;
    sn.cfg.schedule = true;
    sn.cfg.weather_city = "Самарканд".into();
    sn.cfg.live = LiveMode::Video;
    sn.per_mon = true;
    sn.mon_favs = vec![true];
    sn.can_undo = true;
    sn.videos = vec![("One".into(), true, false), ("Two".into(), false, true)];
    sn.videos_total = 30;
    sn.update.text = "Ошибка обновления: нет сети".into();
    sn.update.failed = true;
    sn.weather_status = "нет сети".into();
    sn.status = "ошибка: нет сети".into();
    sn.status_failed = true;
    sn.hotkeys_ok = [true, false, true, false];
    sn
}

/// Строка текста из кадра: её место, размер самого текста и флаги рисования.
struct Line {
    text: String,
    r: RECT,
    w: f32,
    h: f32,
    flags: u32,
}

/// Раздел, нарисованный целиком (холст — во всю высоту содержимого).
struct Laid {
    stops: Vec<Stop>,
    lines: Vec<Line>,
    content_h: f32,
    cx0: f32,
    cwid: f32,
    side: f32,
}

/// Рисует раздел в окне шириной w при масштабе s на холсте такой высоты, чтобы содержимое
/// поместилось целиком, и возвращает всё, что в кадре есть: остановки фокуса и строки текста.
fn lay_out(sn: &Snap, page: usize, w: i32, min_h: i32, s: f32) -> Laid {
    let found = [weather::City {
        name: "Alpha".into(),
        region: String::new(),
        country: "Country".into(),
        lat: 1.0,
        lon: 2.0,
    }];
    let draw = |h: i32| {
        let cv = Canvas::scaled(w, h, s);
        let mut thumbs: Thumbs = Vec::new();
        let mut c = cv.ctx();
        let (content_h, _) = draw_frame(
            &mut c,
            Frame {
                cw: w,
                ch: h,
                page,
                page_t: 1.0,
                scroll: 0.0,
                snap: Some(sn),
                thumbs: &mut thumbs,
                preview_img: None,
                search_status: "Search failed: no network",
                search_failed: true,
                results: &found,
                ring: 0,
            },
        );
        let lines: Vec<Line> = c
            .texts
            .iter()
            .map(|t| {
                let text = String::from_utf16_lossy(&t.s);
                let (tw, th) = c.text_size(&text, t.f);
                Line {
                    text,
                    r: t.r,
                    w: tw,
                    h: th,
                    flags: t.flags,
                }
            })
            .collect();
        let stops = std::mem::take(&mut c.stops);
        (stops, lines, content_h)
    };
    let (_, _, content_h) = draw(min_h);
    let (stops, lines, content_h) = draw((content_h.ceil() as i32 + 8).max(min_h));
    let l = layout(w, s);
    Laid {
        stops,
        lines,
        content_h,
        cx0: l.cx0,
        cwid: l.cwid,
        side: l.side,
    }
}

fn overlap(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Что в раскладке раздела не так (пустой список — всё в порядке):
///   элементы, которые можно нажать, не наезжают друг на друга и не вылезают из своей колонки;
///   каждая строка текста помещается в отведённое ей место по высоте, а строка без многоточия —
///   и по ширине.
fn layout_problems(what: &str, laid: &Laid) -> Vec<String> {
    let mut bad = Vec::new();
    let (col_l, col_r) = (laid.cx0 as i32 - 1, (laid.cx0 + laid.cwid) as i32 + 1);
    for (i, a) in laid.stops.iter().enumerate() {
        let (l, r) = if a.pinned { (0, laid.side as i32) } else { (col_l, col_r) };
        if a.r.left < l || a.r.right > r {
            bad.push(format!(
                "{what}: элемент {} вылез из колонки: {}..{} при {l}..{r}",
                a.id, a.r.left, a.r.right
            ));
        }
        if a.r.right <= a.r.left || a.r.bottom <= a.r.top {
            bad.push(format!("{what}: элемент {} схлопнулся", a.id));
        }
        for b in &laid.stops[i + 1..] {
            if a.id != b.id && overlap(&a.r, &b.r) {
                bad.push(format!("{what}: элементы {} и {} наезжают друг на друга", a.id, b.id));
            }
        }
    }
    for t in &laid.lines {
        let (rw, rh) = ((t.r.right - t.r.left) as f32, (t.r.bottom - t.r.top) as f32);
        let single = t.flags & DT_SINGLELINE != 0;
        if single && t.h > rh + 1.0 {
            bad.push(format!("{what}: «{}» выше своей строки: {} при {rh}", t.text, t.h));
        }
        if single && t.flags & DT_END_ELLIPSIS == 0 && t.w > rw + 1.0 {
            bad.push(format!("{what}: «{}» шире своего места: {} при {rw}", t.text, t.w));
        }
    }
    bad
}

/// Проверяет раскладку всех разделов при трёх размерах текста: 100, 150 и 225 %.
/// Окно при крупном тексте открывается во столько же раз больше (placement::default_size),
/// поэтому холсты — 960×660, 1440×990 и 2160×1485.
fn check_layout_at_every_text_size(sn: &Snap) -> Vec<String> {
    let mut bad = Vec::new();
    for page in 0..PAGES.len() {
        let base = lay_out(sn, page, 960, 660, 1.0);
        // в кадре есть что проверять: меню (8 разделов и название) и сам раздел
        // (в «Мониторах» при одном мониторе нажимать нечего — там только текст)
        assert!(
            base.stops.len() >= PAGES.len() && base.lines.len() > PAGES.len() + 2,
            "раздел {page} пуст"
        );
        bad.extend(layout_problems(&format!("раздел {page}, текст 100 %"), &base));
        for (pct, s) in [(150, 1.5f32), (225, 2.25)] {
            let what = format!("раздел {page}, текст {pct} %");
            let big = lay_out(sn, page, (960.0 * s) as i32, (660.0 * s) as i32, s);
            bad.extend(layout_problems(&what, &big));
            // те же элементы в том же порядке, только крупнее: строки и карточки выросли вместе с текстом
            if big.stops.len() != base.stops.len() {
                bad.push(format!("{what}: элементов {} вместо {}", big.stops.len(), base.stops.len()));
                continue;
            }
            for (a, b) in base.stops.iter().zip(&big.stops) {
                let (ha, hb) = ((a.r.bottom - a.r.top) as f32, (b.r.bottom - b.r.top) as f32);
                if a.id != b.id || (hb - ha * s).abs() > 2.0 {
                    bad.push(format!("{what}: элемент {} высотой {hb}, а ждали {}", b.id, ha * s));
                }
            }
            if (big.content_h - base.content_h * s).abs() > base.content_h * s * 0.01 + 4.0 {
                bad.push(format!("{what}: высота раздела {} вместо {}", big.content_h, base.content_h * s));
            }
            // и сам текст стал крупнее во столько же раз (шрифты округляются до целых точек)
            for (a, b) in base.lines.iter().zip(&big.lines) {
                if a.text == b.text && (b.h < a.h * s * 0.93 || b.h > a.h * s * 1.07) {
                    bad.push(format!("{what}: «{}» высотой {} вместо {}", b.text, b.h, a.h * s));
                }
            }
        }
    }
    bad
}

#[test]
fn layout_check_notices_real_problems() {
    // сама проверка не «слепая»: наезд, вылет из колонки и длинную строку она замечает
    let stop = |id: usize, left: i32, right: i32| Stop {
        r: RECT {
            left,
            top: 100,
            right,
            bottom: 140,
        },
        id,
        group: 0,
        grid: false,
        on: false,
        pinned: false,
        rad: -1.0,
    };
    let line = |w: f32, flags: u32| Line {
        text: "text".into(),
        r: RECT {
            left: 260,
            top: 10,
            right: 360,
            bottom: 30,
        },
        w,
        h: 18.0,
        flags,
    };
    let laid = |stops: Vec<Stop>, lines: Vec<Line>| Laid {
        stops,
        lines,
        content_h: 600.0,
        cx0: 252.0,
        cwid: 676.0,
        side: 220.0,
    };
    let ok = laid(vec![stop(1, 260, 400), stop(2, 408, 500)], vec![line(90.0, DT_SINGLELINE)]);
    assert!(layout_problems("ok", &ok).is_empty());
    let overlapped = laid(vec![stop(1, 260, 400), stop(2, 390, 500)], Vec::new());
    assert_eq!(layout_problems("x", &overlapped).len(), 1, "наезд двух элементов");
    let outside = laid(vec![stop(1, 800, 960)], Vec::new());
    assert_eq!(layout_problems("x", &outside).len(), 1, "элемент правее колонки");
    let long = laid(Vec::new(), vec![line(140.0, DT_SINGLELINE)]);
    assert_eq!(layout_problems("x", &long).len(), 1, "строка шире своего места");
    // с многоточием длинная строка не вылезает — её обрежет само рисование
    let cut = laid(Vec::new(), vec![line(140.0, DT_SINGLELINE | DT_END_ELLIPSIS)]);
    assert!(layout_problems("x", &cut).is_empty());
    let tall = laid(
        Vec::new(),
        vec![Line {
            h: 26.0,
            ..line(90.0, DT_SINGLELINE)
        }],
    );
    assert_eq!(layout_problems("x", &tall).len(), 1, "строка выше своего места");
}

#[test]
fn layout_holds_at_every_text_size() {
    let bad = check_layout_at_every_text_size(&busy_snap());
    assert!(bad.is_empty(), "раскладка сломалась:\n{}", bad.join("\n"));
}

#[test]
fn large_text_in_a_small_window_is_laid_out_like_the_smallest_window() {
    // Окно не выросло (его уменьшили руками или экран мал), а текст 225 %: увеличение ограничено
    // так, чтобы макет был не теснее самого маленького разрешённого окна (760×480 при 100 %).
    let s = access::effective(1.0, 2.25, 960, 660);
    assert_eq!(s, 1.25, "окно 960×660 вмещает увеличение в 1,25 раза");
    assert!(960.0 / s >= access::MIN_W && 660.0 / s >= access::MIN_H);
    let sn = busy_snap();
    let mut bad = Vec::new();
    for page in 0..PAGES.len() {
        // само маленькое окно при обычном тексте — и то же окно 960×660 с увеличением
        bad.extend(layout_problems(
            &format!("раздел {page}, окно 760×480"),
            &lay_out(&sn, page, 760, 480, 1.0),
        ));
        bad.extend(layout_problems(
            &format!("раздел {page}, окно 960×660, текст 225 %"),
            &lay_out(&sn, page, 960, 660, s),
        ));
    }
    assert!(bad.is_empty(), "раскладка сломалась:\n{}", bad.join("\n"));
}

/// Сохраняет кадр в файл BMP (24 бита на точку, строки снизу вверх).
fn save_bmp(path: &std::path::Path, w: i32, h: i32, px: &[u32]) {
    let row = (w as usize * 3).div_ceil(4) * 4;
    let size = 54 + row * h as usize;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    for y in (0..h).rev() {
        let start = out.len();
        for x in 0..w {
            out.extend_from_slice(&px[(y * w + x) as usize].to_le_bytes()[..3]);
        }
        out.resize(start + row, 0);
    }
    std::fs::write(path, out).unwrap_or_else(|e| panic!("не записался {}: {e}", path.display()));
}

// Картинки для просмотра глазами: окно настроек с рамкой фокуса в тёмной и светлой теме.
// Обычный прогон тестов ничего на диск не пишет, поэтому тест выключен; запуск:
//   cargo test -- --ignored focus_ring_pictures
// Папка — из переменной HORA_SHOTS_DIR, а без неё — target/shots/focus внутри проекта.
#[test]
#[ignore]
fn focus_ring_pictures() {
    use super::super::preview::build_preview;
    use crate::config::{Backdrop, UiLang};
    let out = std::env::var_os("HORA_SHOTS_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/shots/focus"));
    std::fs::create_dir_all(&out).unwrap();
    crate::i18n::set_lang(UiLang::Ru);
    // фон «рабочего стола» для миниатюр и предпросмотра часов — во временной папке, за собой убираем
    let tmp = std::env::temp_dir().join(format!("hora-ui-keys-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let (bw, bh) = (640i32, 360i32);
    let mut raw = b"WCBG".to_vec();
    raw.extend_from_slice(&bw.to_le_bytes());
    raw.extend_from_slice(&bh.to_le_bytes());
    for y in 0..bh {
        for x in 0..bw {
            // закат: сверху тёмно-синий, к низу тёплый
            let t = y as f32 / bh as f32;
            let k = 0.85 + 0.15 * (x as f32 / bw as f32);
            let ch = |a: f32, b: f32| ((a + (b - a) * t) * k) as u8;
            raw.extend_from_slice(&[ch(96.0, 70.0), ch(48.0, 110.0), ch(30.0, 214.0), 0]);
        }
    }
    std::fs::write(crate::bg::file_for(&tmp, 0), raw).unwrap();
    let mut sn = snap();
    sn.cache = tmp.clone();
    sn.cfg.backdrop = Backdrop::On;
    sn.cfg.weather_city = "Самарканд".into();
    sn.per_mon = true;
    sn.mon_favs = vec![false];
    // предпросмотр часов собирает тот же код, что и в окне
    let mut st = State::new(std::ptr::null_mut(), 1.0, crate::gdip::get().unwrap());
    build_preview(&mut st, &sn.cfg, &sn.cache, 640, 360, None);
    let preview = st.preview.as_ref().map(|p| &p.img);
    let cv = Canvas::new(960, 660);
    let shots = [
        ("clock-dark", false, P_CLOCK, Command::Style(1).id()),
        ("clock-light", true, P_CLOCK, Command::ClockOn.id()),
        ("wallpaper-dark", false, P_WALLS, Command::Fav.id()),
        ("wallpaper-light", true, P_WALLS, NAV + P_CLOCK),
        ("extra-look-dark", false, 3, Command::Pos(2).id()),
        ("extra-look-light", true, 3, SLIDER_PLATE),
        ("extra-weather-dark", false, P_WEATHER, CITY_EDIT),
        ("extra-wallpaper-thumb-light", true, P_WALLS, Command::FavMon(0).id()),
    ];
    for (name, light, page, id) in shots {
        set_palette(Palette::plain(light));
        let mut shot = Shot::new(&sn, page, 0);
        shot.preview = preview;
        // первый проход — узнать, где элемент; второй — с прокруткой к нему и рамкой
        let (_, stops, content_h) = shoot(&cv, &mut shot);
        let stop = stops
            .iter()
            .find(|s| s.id == id)
            .unwrap_or_else(|| panic!("{name}: элемента {id} нет"));
        if !stop.pinned {
            let max = (content_h - cv.h as f32).max(0.0);
            let (top, bottom) = (stop.r.top as f32, stop.r.bottom as f32);
            shot.scroll = focus::reveal(top, bottom, 0.0, 0.0, cv.h as f32, max, REVEAL_MARGIN);
        }
        shot.ring = id;
        shoot(&cv, &mut shot);
        save_bmp(&out.join(format!("{name}.bmp")), cv.w, cv.h, &cv.pixels());
    }
    set_palette(Palette::DARK);
    let _ = std::fs::remove_dir_all(&tmp);
}

// Картинки для просмотра глазами: специальные возможности. Высокая контрастность (с подставными
// системными цветами — настройки Windows тест не трогает), крупный текст и тёмная тема с
// исправленным цветом текста на кнопках. Запуск:
//   cargo test -- --ignored accessibility_pictures
// Папка — из переменной HORA_SHOTS_DIR, а без неё — target/shots/access внутри проекта.
// Заодно проверяет раскладку при крупном тексте на обоих языках интерфейса.
#[test]
#[ignore]
fn accessibility_pictures() {
    use super::super::access::SysColors;
    use super::super::preview::build_preview;
    use crate::config::{Backdrop, UiLang};
    let out = std::env::var_os("HORA_SHOTS_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/shots/access"));
    std::fs::create_dir_all(&out).unwrap();
    // фон «рабочего стола» для миниатюр и предпросмотра часов — во временной папке, за собой убираем
    let tmp = std::env::temp_dir().join(format!("hora-ui-access-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let (bw, bh) = (640i32, 360i32);
    let mut raw = b"WCBG".to_vec();
    raw.extend_from_slice(&bw.to_le_bytes());
    raw.extend_from_slice(&bh.to_le_bytes());
    for y in 0..bh {
        for x in 0..bw {
            // закат: сверху тёмно-синий, к низу тёплый
            let t = y as f32 / bh as f32;
            let k = 0.85 + 0.15 * (x as f32 / bw as f32);
            let ch = |a: f32, b: f32| ((a + (b - a) * t) * k) as u8;
            raw.extend_from_slice(&[ch(96.0, 70.0), ch(48.0, 110.0), ch(30.0, 214.0), 0]);
        }
    }
    std::fs::write(crate::bg::file_for(&tmp, 0), raw).unwrap();

    for lang in [UiLang::En, UiLang::Ru] {
        crate::i18n::set_lang(lang);
        let bad = check_layout_at_every_text_size(&busy_snap());
        assert!(bad.is_empty(), "язык {lang:?}: раскладка сломалась:\n{}", bad.join("\n"));
    }
    // дальше — картинки, на русском
    let mut sn = busy_snap();
    sn.cache = tmp.clone();
    sn.cfg.backdrop = Backdrop::On;
    sn.cur_fav = true;

    // кадр окна w×h при масштабе s: раздел page, мышь над элементом hover, рамка фокуса на ring
    let shot = |name: &str, (w, h, s): (i32, i32, f32), page: usize, hover: usize, ring: usize| {
        let cv = Canvas::scaled(w, h, s);
        let l = layout(w, s);
        // предпросмотр часов собирает тот же код, что и в окне, — в размере этого кадра
        let mut st = State::new(std::ptr::null_mut(), s, crate::gdip::get().unwrap());
        build_preview(&mut st, &sn.cfg, &sn.cache, l.prev_w as i32, l.prev_h as i32, None);
        let mut thumbs: Thumbs = Vec::new();
        let mut c = cv.ctx();
        (c.hover, c.hover_t) = (hover, 1.0);
        draw_frame(
            &mut c,
            Frame {
                cw: w,
                ch: h,
                page,
                page_t: 1.0,
                scroll: 0.0,
                snap: Some(&sn),
                thumbs: &mut thumbs,
                preview_img: st.preview.as_ref().map(|p| &p.img),
                search_status: "",
                search_failed: false,
                results: &[],
                ring,
            },
        );
        // SAFETY: cv.dc — живой контекст холста, тот же, что в c.hdc.
        unsafe { flush_texts(&mut c, cv.dc) };
        drop(c);
        save_bmp(&out.join(format!("{name}.bmp")), w, h, &cv.pixels());
    };
    let normal = (960, 660, 1.0);

    // высокая контрастность: «Обои» и «Оформление», белое на чёрном и чёрное на белом;
    // мышь наведена на кнопку (рамка цвета «ссылки»), рамка фокуса — на другом элементе
    for (white_on_black, tag) in [(true, "black"), (false, "white")] {
        set_palette(Palette::contrast(&SysColors::fake(white_on_black)));
        shot(
            &format!("contrast-{tag}-wallpaper"),
            normal,
            P_WALLS,
            Command::Fav.id(),
            Command::Pause.id(),
        );
        shot(
            &format!("contrast-{tag}-look"),
            normal,
            3,
            Command::Pos(2).id(),
            Command::Color(1).id(),
        );
    }

    // крупный текст: «Часы» при 150 и 225 % (окно во столько же раз больше обычного) и при 225 %
    // в окне обычного размера (увеличение ограничено размером окна — 1,25 раза)
    set_palette(Palette::DARK);
    shot("text-150-clock", (1440, 990, 1.5), P_CLOCK, 0, 0);
    shot("text-225-clock", (2160, 1485, 2.25), P_CLOCK, 0, 0);
    let small = access::effective(1.0, 2.25, 960, 660);
    shot("text-225-clock-in-default-window", (960, 660, small), P_CLOCK, 0, 0);
    set_palette(Palette::LIGHT);
    shot("text-150-clock-light", (1440, 990, 1.5), P_CLOCK, 0, 0);

    // тёмная тема: тёмный текст на оранжевых кнопках и выбранных «таблетках» (был белый, контраст 2,96)
    set_palette(Palette::DARK);
    shot("dark-wallpaper-fixed-button", normal, P_WALLS, 0, 0);
    shot("dark-wallpaper-fixed-button-hover", normal, P_WALLS, Command::Next.id(), 0);
    // и то же окно шириной с наименьшее разрешённое: кнопки переносятся, а не вылезают за край
    shot("dark-wallpaper-smallest-window", (760, 480, 1.0), P_WALLS, 0, 0);

    set_palette(Palette::DARK);
    let _ = std::fs::remove_dir_all(&tmp);
}
