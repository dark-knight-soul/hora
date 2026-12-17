// Сборка одного кадра окна: буфер в памяти, раскладка по ширине, содержимое раздела, полоса
// прокрутки, боковое меню — и вывод готовой картинки на экран одним махом (без мерцания).
use super::access;
use super::anim::kick;
use super::draw::{flush_texts, Ctx};
use super::focus::{self, Stop};
use super::pages::{self, scale, Page};
use super::preview::build_preview;
use super::theme::{self, accent, argb_of, bg, mix_argb, nav_active, nav_hover, nav_icon_on, outline, scrollbar, sidebar};
use super::theme::{t_main, t_nav_on, t_off, t_sec};
use super::{Fonts, FrameBuf, Img, Shown, Snap, State, Thumbs, F, NAV, PAGES, PAGE_ICONS, P_WEATHER};
use crate::gdip::G;
use crate::i18n::tr;
use crate::menu::Command;
use crate::weather;
use std::cell::Cell;
use std::ffi::c_void;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, IsIconic};

/// Сколько памяти сейчас занимает программа, в десятых долях мегабайта — ровно то, что видно на
/// экране («12.3 МБ» — это 123). Сравнивая такие числа, легко понять, изменилась ли надпись.
pub(super) fn memory_tenths() -> u32 {
    use windows_sys::Win32::System::ProcessStatus::*;
    // SAFETY: PROCESS_MEMORY_COUNTERS_EX — простая структура из чисел (нули корректны), её размер записан
    // в cb и передан функции — больше она не запишет. Приведение указателя к базовой структуре требует сам API.
    unsafe {
        let mut pmc: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        K32GetProcessMemoryInfo(
            windows_sys::Win32::System::Threading::GetCurrentProcess(),
            &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
            pmc.cb,
        );
        (pmc.PrivateUsage as f64 / 1024.0 / 1024.0 * 10.0).round() as u32
    }
}

/// Десятые доли мегабайта как текст: 123 — «12.3».
pub(super) fn memory_text(tenths: u32) -> String {
    format!("{}.{}", tenths / 10, tenths % 10)
}

// замер скорости отрисовки окна: (кадров, суммарно мкс, худший кадр мкс)
thread_local! {
    pub(super) static PAINT_STATS: Cell<(u32, u64, u64)> = const { Cell::new((0, 0, 0)) };
}

// SAFETY: st.hwnd — живое окно настроек, hdc — контекст от BeginPaint; вызов из потока окна.
pub(super) unsafe fn paint(st: &mut State, hdc: HDC, snap: Option<&Snap>) {
    let t0 = std::time::Instant::now();
    paint_inner(st, hdc, snap);
    let us = t0.elapsed().as_micros() as u64;
    PAINT_STATS.with(|s| {
        let (n, sum, max) = s.get();
        s.set((n + 1, sum + us, max.max(us)));
    });
}

/// Раскладка окна по ширине: боковое меню слева, колонка содержимого и предпросмотр в ней.
struct Layout {
    side: f32,   // ширина бокового меню
    cwid: f32,   // ширина колонки содержимого
    cx0: f32,    // её левый край
    prev_w: f32, // размер предпросмотра часов (16:9)
    prev_h: f32,
}

/// Считает раскладку для окна шириной cw точек при масштабе s.
fn layout(cw: i32, s: f32) -> Layout {
    let p = |v: f32| v * s;
    let side = p(220.0);
    // на широком (развёрнутом) окне содержимое не растягиваем бесконечно: колонка до 900 px по центру
    let free = cw as f32 - side - p(64.0);
    let cwid = free.min(p(900.0)).floor();
    let cx0 = (side + p(32.0) + ((free - cwid) / 2.0).max(0.0)).floor();
    let prev_w = cwid.min(p(640.0));
    let prev_h = prev_w * 9.0 / 16.0;
    Layout {
        side,
        cwid,
        cx0,
        prev_w,
        prev_h,
    }
}

/// Полоса прокрутки: (верх, высота) ползунка или None, когда всё содержимое помещается в окно.
/// view — высота окна, content_h — высота содержимого, scroll — на сколько оно прокручено.
fn scrollbar_at(view: f32, content_h: f32, scroll: f32, s: f32) -> Option<(f32, f32)> {
    let p = |v: f32| v * s;
    if content_h > view {
        let track_h = view - p(16.0);
        let bar_h = (track_h * view / content_h).max(p(40.0));
        let bar_y = p(8.0) + (track_h - bar_h) * (scroll / (content_h - view)).clamp(0.0, 1.0);
        Some((bar_y, bar_h))
    } else {
        None
    }
}

/// Буфер кадра под окно cw×ch: рисуем в память, потом одним махом на экран — без мерцания.
/// Размер окна поменялся — буфер создаётся заново.
// SAFETY: hdc — контекст от BeginPaint. Прежний буфер разбирается в том же порядке, в каком собран;
// BITMAPINFO — простая структура (нули корректны), размер заголовка выставлен.
unsafe fn frame_dc(st: &mut State, hdc: HDC, cw: i32, ch: i32) -> HDC {
    if st.buf.map(|b| b.w != cw || b.h != ch).unwrap_or(true) {
        if let Some(b) = st.buf.take() {
            SelectObject(b.dc, b.old);
            DeleteObject(b.bmp as _);
            DeleteDC(b.dc);
        }
        let dc = CreateCompatibleDC(hdc);
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = cw;
        bi.bmiHeader.biHeight = -ch;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        let old = SelectObject(dc, bmp as _);
        st.buf = Some(FrameBuf {
            dc,
            bmp,
            old,
            w: cw,
            h: ch,
        });
        return dc;
    }
    st.buf.map(|b| b.dc).unwrap_or(std::ptr::null_mut())
}

// SAFETY: st.hwnd — живое окно настроек, hdc — контекст от BeginPaint; вызов из потока окна.
// Холст GDI+ (g) создаётся поверх буфера кадра и удаляется до вывода текста и до BitBlt; всё, что
// рисует Ctx, происходит между этими двумя точками, — на это опираются блоки unsafe в draw и icons.
unsafe fn paint_inner(st: &mut State, hdc: HDC, snap: Option<&Snap>) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    GetClientRect(st.hwnd, &mut rc);
    let (cw, ch) = (rc.right.max(1), rc.bottom.max(1));
    // свёрнутое окно: размер почти нулевой — рисовать нечего (раньше тут предпросмотр получал
    // отрицательную ширину и программа падала)
    if IsIconic(st.hwnd) != 0 || cw < 64 || ch < 64 {
        return;
    }
    let mdc = frame_dc(st, hdc, cw, ch);
    // «Размер текста» из специальных возможностей Windows увеличивает всё окно целиком (как масштаб
    // в браузере) — насколько позволяет размер окна. При обычных 100 % масштаб равен масштабу экрана.
    let s = access::effective(st.dpi_s, access::get().text, cw, ch);
    if s != st.s {
        st.s = s;
        st.fonts = Fonts::new(s);
        st.fonts_new = true; // поле ввода города получит новый шрифт сразу после кадра
    }
    if let Some(sn) = snap {
        theme::apply(sn.cfg.ui_theme);
    }

    // предпросмотр и миниатюры готовим до начала рисования (им нужен &mut st)
    let Layout { prev_w, prev_h, .. } = layout(cw, s);
    if let Some(sn) = snap {
        if st.page == 2 || st.page == 3 || st.page == P_WEATHER {
            build_preview(st, &sn.cfg, &sn.cache, prev_w as i32, prev_h as i32, sn.weather.as_ref());
        }
    }

    let mut g: G = std::ptr::null_mut();
    (st.gp.from_hdc)(mdc, &mut g);
    (st.gp.smoothing)(g, 4);
    (st.gp.interp)(g, 7);
    let mut c = Ctx::new(st.gp, g, mdc, s, &st.fonts, ch as f32);
    (c.hover, c.hover_prev, c.hover_t, c.prev_t, c.switch_anim) = (st.hover, st.hover_prev, st.hover_t, st.prev_t, st.switch_anim);
    c.mem = memory_tenths();
    let shift = pages::shift(st.scroll, st.page_t, s);
    let (content_h, st_edit_rect) = draw_frame(
        &mut c,
        Frame {
            cw,
            ch,
            page: st.page,
            page_t: st.page_t,
            scroll: st.scroll,
            snap,
            thumbs: &mut st.thumbs,
            preview_img: st.preview.as_ref().map(|p| &p.img),
            search_status: &st.search_status,
            search_failed: st.search_failed,
            results: &st.results,
            // рамка фокуса — только пока человек пользуется клавиатурой
            ring: if st.focus_ring { st.focus } else { 0 },
        },
    );

    // фигуры готовы — завершаем GDI+ и выводим текст обычным GDI (ClearType)
    (st.gp.del_graphics)(g);
    flush_texts(&mut c, mdc);
    let slider_track = c.slider_track;
    let hits = std::mem::take(&mut c.hits);
    let stops = std::mem::take(&mut c.stops);
    // что в этом кадре может устареть само — по таймеру окно сверит это с настоящим
    let shown = Shown {
        loading: snap.is_none(),
        mem: c.mem,
        mem_pill: c.mem_pill,
        mem_line: c.mem_line,
        next_min: c.next_min,
        autostart: snap.and_then(|sn| {
            stops
                .iter()
                .find(|stop| stop.id == Command::Autostart.id())
                .map(|stop| (sn.autostart, stop.r))
        }),
    };
    drop(c);
    st.shown = shown;
    st.hits = hits;
    st.edit_rect = st_edit_rect;
    if snap.is_some() {
        // без данных программы (она на миг занята) содержимое не рисовалось — прокрутку и фокус не трогаем
        keep_frame(st, content_h, slider_track, ch);
        keep_focus(st, stops, shift, ch);
    }
    BitBlt(hdc, 0, 0, cw, ch, mdc, 0, 0, SRCCOPY);
}

/// Всё, из чего складывается кадр, кроме кисти: размер окна, раздел и его данные.
pub(super) struct Frame<'a> {
    pub(super) cw: i32, // размер окна в точках
    pub(super) ch: i32,
    pub(super) page: usize,
    pub(super) page_t: f32, // насколько раздел «въехал» после переключения (0..1)
    pub(super) scroll: f32,
    pub(super) snap: Option<&'a Snap>, // данные программы; None — она на миг занята
    pub(super) thumbs: &'a mut Thumbs,
    pub(super) preview_img: Option<&'a Img>,
    pub(super) search_status: &'a str,
    pub(super) search_failed: bool, // search_status — сообщение об ошибке
    pub(super) results: &'a [weather::City],
    pub(super) ring: usize, // вокруг какого элемента нарисовать рамку фокуса (0 — рамки нет)
}

/// Рисует кадр целиком: фон, содержимое раздела, полосу прокрутки, боковое меню и рамку фокуса.
/// Окно здесь не нужно — тот же код рисует на холсте в памяти в тестах.
/// Возвращает высоту содержимого (для прокрутки) и место поля ввода города.
pub(super) fn draw_frame(c: &mut Ctx, f: Frame) -> (f32, Option<RECT>) {
    let s = c.s;
    let p = scale(s);
    let (cw, ch) = (f.cw as f32, f.ch as f32);
    let Layout {
        side,
        cwid,
        cx0,
        prev_w,
        prev_h,
    } = layout(f.cw, s);

    // фон
    c.fill_rr(-10.0, -10.0, cw + 20.0, ch + 20.0, 0.0, bg());

    let mut content_h = 0.0;
    let mut edit_rect: Option<RECT> = None;
    if let Some(sn) = f.snap {
        let mut pg = Page {
            x: cx0,
            w: cwid,
            s,
            scroll: f.scroll,
            sn,
            thumbs: f.thumbs,
            preview_img: f.preview_img,
            prev_w,
            prev_h,
            search_status: f.search_status,
            search_failed: f.search_failed,
            results: f.results,
            edit_rect: None,
        };
        content_h = pages::draw(c, &mut pg, f.page, f.page_t);
        edit_rect = pg.edit_rect;
    } else {
        c.text(
            cx0,
            p(28.0),
            p(400.0),
            p(36.0),
            tr("Загрузка…"),
            F::Title,
            t_off(),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
    }

    // полоса прокрутки
    if let Some((bar_y, bar_h)) = scrollbar_at(ch, content_h, f.scroll, s) {
        c.fill_rr(cw - p(10.0), bar_y, p(4.0), bar_h, p(2.0), scrollbar());
    }

    // боковое меню (рисуем последним — поверх прокручиваемого содержимого)
    draw_sidebar(c, f.page, side, ch);

    // рамка фокуса — поверх всего; без клавиатуры (ring == 0) кадр остаётся прежним до точки
    if f.ring != 0 {
        if let Some(stop) = c.stops.iter().find(|st| st.id == f.ring).copied() {
            c.focus_frame(&stop.r, stop.rad);
        }
    }
    (content_h, edit_rect)
}

/// Сколько места оставить между элементом в фокусе и краем окна, когда содержимое подкручивается
/// к нему (при масштабе 100 %): рамка видна целиком, и над/под ней остаётся немного соседей.
const REVEAL_MARGIN: f32 = 24.0;

/// Запоминает остановки фокуса нового кадра. Элемент в фокусе пропал (настройку поменяли —
/// кнопки не стало) — фокус переходит на ближайший. После перехода с клавиатуры (st.reveal)
/// подкручивает содержимое так, чтобы элемент в фокусе был виден целиком.
// SAFETY: st.hwnd — живое окно настроек; вызов из его потока.
unsafe fn keep_focus(st: &mut State, stops: Vec<Stop>, shift: f32, ch: i32) {
    // где элемент в фокусе стоял в прошлом кадре; раздел сменился — прежнее место ничего не значит
    let was = if st.stops_page == st.page {
        focus::was_at(&st.stops, st.focus, (shift - st.stops_shift) as i32)
    } else {
        None
    };
    let now = focus::resolve(&stops, st.focus, was, NAV + st.page);
    (st.stops, st.stops_shift, st.stops_page) = (stops, shift, st.page);
    if now != st.focus {
        st.focus = now;
        if st.focus_ring {
            // рамку этот кадр нарисовать не мог (элемента уже нет) — сразу следующий, с рамкой на новом месте
            st.reveal = true;
            InvalidateRect(st.hwnd, std::ptr::null(), 0);
        }
    }
    if !st.reveal {
        return;
    }
    // без клавиатуры ничего само не прокручивается: мышью человек видит, куда нажимает
    st.reveal = false;
    let Some(stop) = st.stops.iter().find(|s| s.id == st.focus && st.focus_ring).copied() else {
        return;
    };
    if !stop.pinned {
        let max = (st.content_h - ch as f32).max(0.0);
        let target = focus::reveal(
            stop.r.top as f32,
            stop.r.bottom as f32,
            shift,
            st.scroll_target,
            ch as f32,
            max,
            REVEAL_MARGIN * st.s,
        );
        if target != st.scroll_target {
            st.scroll_target = target;
            kick(st.hwnd, st);
        }
    }
}

/// Запоминает итог кадра: высоту содержимого и дорожку ползунка. Если содержимое стало короче,
/// подтягивает прокрутку, чтобы внизу не осталось пустоты.
// SAFETY: st.hwnd — живое окно настроек; вызов из его потока.
unsafe fn keep_frame(st: &mut State, content_h: f32, slider_track: Option<(f32, f32)>, ch: i32) {
    st.content_h = content_h;
    st.slider_track = slider_track;
    let max = (content_h - ch as f32).max(0.0);
    if st.scroll > max || st.scroll_target > max {
        st.scroll = st.scroll.min(max);
        st.scroll_target = st.scroll_target.min(max);
        InvalidateRect(st.hwnd, std::ptr::null(), 0); // содержимое укоротилось — сразу без пустоты
    }
}

/// Боковое меню: логотип, список разделов и «таблетка» с занятой памятью внизу.
/// page — выбранный раздел, side — ширина меню, ch — высота окна.
fn draw_sidebar(c: &mut Ctx, page: usize, side: f32, ch: f32) {
    let p = scale(c.s);
    c.fill_rr(-10.0, -10.0, side + 10.0, ch + 20.0, 0.0, sidebar());
    if let Some(line) = outline() {
        // высокая контрастность: меню и содержимое одного цвета — между ними черта
        // (минус полточки: у GDI+ целая координата — середина точки, а черта должна быть чёткой)
        c.fill_rr(side - p(1.0) - 0.5, -10.0, p(1.0), ch + 20.0, 0.0, line);
    }
    // логотип Hora: горы и солнце на светлой плитке (как значок программы)
    let (lx, ly) = (p(26.0), p(36.0));
    c.logo(lx, ly - p(16.0), p(32.0));
    c.text(
        lx + p(42.0),
        ly - p(16.0),
        p(150.0),
        p(32.0),
        "Hora",
        F::Logo,
        t_main(),
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    let mut ny = p(84.0);
    // для клавиатуры меню — один список: Tab встаёт на открытый раздел, по строкам ходят стрелки
    c.pinned = true;
    c.group_begin(true);
    for (i, name) in PAGES.iter().enumerate() {
        let id = NAV + i;
        let (nx, nw, nh) = (p(12.0), side - p(24.0), p(42.0));
        let active = page == i;
        let fill = if active {
            nav_active()
        } else {
            mix_argb(sidebar(), nav_hover(), c.hv(id))
        };
        if active || c.hv(id) > 0.01 {
            c.fill_rr(nx, ny, nw, nh, nh / 2.0, fill);
        }
        if active && outline().is_none() {
            // метка выбранного раздела — короткая полоска цвета акцента слева
            // (в высокой контрастности строка и так залита цветом выделения)
            c.fill_rr(nx + p(4.0), ny + nh * 0.3, p(3.0), nh * 0.4, p(1.5), accent());
        }
        if !active {
            c.edge(nx, ny, nw, nh, nh / 2.0, id, false);
        }
        let icol = if active { nav_icon_on() } else { argb_of(t_sec()) };
        c.icon(PAGE_ICONS[i], nx + p(16.0), ny + (nh - p(20.0)) / 2.0, p(20.0), icol, fill);
        c.text(
            nx + p(48.0),
            ny,
            nw - p(52.0),
            nh,
            tr(name),
            F::Body,
            if active { t_nav_on() } else { t_sec() },
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        c.hit_as(nx, ny, nw, nh, id, -1.0, active);
        ny += nh + p(4.0);
    }
    c.group_end();
    c.pinned = false;
    // внизу — сколько памяти занимает программа (маленькая «таблетка»)
    let mem = if crate::i18n::en() {
        format!("Memory: {} MB", memory_text(c.mem))
    } else {
        format!("Память: {} МБ", memory_text(c.mem))
    };
    // в самом низком окне «таблетка» наезжала на последнюю строку меню — там её не рисуем
    // (та же цифра есть в разделе «Прочее»)
    if ny > ch - p(48.0) {
        return;
    }
    let mw = c.text_w(&mem, F::Small) + p(24.0);
    // цифра меняется сама — окно по таймеру перерисует только эту полоску меню (во всю его
    // ширину: с новой цифрой «таблетка» может стать шире или уже)
    c.mem_pill = Some(c.rect(0.0, ch - p(48.0), side, p(28.0)));
    c.fill_rr(p(20.0), ch - p(48.0), mw, p(28.0), p(14.0), nav_hover());
    c.edge(p(20.0), ch - p(48.0), mw, p(28.0), p(14.0), 0, false);
    c.text(
        p(20.0),
        ch - p(48.0),
        mw,
        p(28.0),
        &mem,
        F::Small,
        t_sec(),
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
}

#[cfg(test)]
mod tests;
