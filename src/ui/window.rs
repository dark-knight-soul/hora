// Оконная процедура окна настроек: разбирает сообщения Windows и раздаёт их обработчикам.
use super::access;
use super::anim::{on_frame, ANIM_RUN, FRAME_PENDING};
use super::city::{on_search_done, place_edit, start_search};
use super::input::{autostart_cached, end_drag, forget_press, on_lbutton_down, on_lbutton_up, on_mouse_leave, on_mouse_move};
use super::input::{on_wheel, slider_to};
use super::keys::{on_key_down, save_slider, sync_edit_focus};
use super::page_wallpaper::minutes_left;
use super::paint::{memory_tenths, paint, PAINT_STATS};
use super::placement::save_placement;
use super::theme::{apply_titlebar, bg, t_main};
use super::{title, Shown, Snap, F, T_REFRESH, UI, UI_HWND, WM_FRAME, WM_MOUSELEAVE_, WM_SEARCH, WM_SEARCH_DONE};
use crate::app::with_app;
use crate::menu::VPICK_MAX;
use crate::msg::T_TRIM;
use crate::util;
use std::cell::Cell;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    // кисть фона поля ввода: (кисть, её цвет) — отдельно от UI, чтобы не было двойного заёма
    static EDIT_BRUSH: Cell<(HBRUSH, u32)> = const { Cell::new((std::ptr::null_mut(), u32::MAX)) };
}

// SAFETY: оконная процедура — её зовёт Windows из потока окна с настоящими hwnd и параметрами сообщения.
// Указатели в lParam (WM_GETMINMAXINFO, WM_DPICHANGED) принимаем как есть, как это делает любая программа
// Windows: их даёт система. Наши собственные сообщения с указателем (WM_SEARCH_DONE) так не доверяют —
// там посылка сверяется со списком выданных (util::parcel_take).
pub(super) unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let lx = (lp & 0xFFFF) as i16 as i32;
    let ly = ((lp >> 16) & 0xFFFF) as i16 as i32;
    match msg {
        WM_PAINT => on_paint(hwnd),
        WM_ERASEBKGND => 1,
        // цвета поля ввода — под тему окна
        WM_CTLCOLOREDIT => on_ctlcolor_edit(wp as HDC),
        WM_SEARCH => {
            start_search(hwnd);
            0
        }
        WM_SEARCH_DONE => on_search_done(hwnd, lp),
        // В Windows что-то поменяли: светлый/тёмный режим, высокую контрастность (её цвета), «Размер
        // текста», анимации. Какое из трёх сообщений придёт, зависит от настройки, — ловим все и
        // перечитываем всё разом.
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => on_setting_change(hwnd),
        WM_MOUSEMOVE if UI.with(|u| u.borrow().as_ref().map(|s| s.dragging).unwrap_or(false)) => {
            if wp & 0x0001 == 0 {
                // кнопку отпустили, а мы этого не увидели — заканчиваем перетаскивание
                end_drag();
                windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
            } else {
                slider_to(hwnd, lx, false);
            }
            0
        }
        // захват мыши отобрали (Alt+Tab, чужое окно, блокировка) — ползунок «отпускаем» и сохраняем,
        // а начатое нажатие на кнопку отменяем: отпускания мы уже не увидим
        WM_CAPTURECHANGED => {
            end_drag();
            forget_press();
            0
        }
        WM_MOUSEMOVE => on_mouse_move(hwnd, lx, ly, wp & 0x0001 != 0),
        WM_MOUSELEAVE_ => on_mouse_leave(hwnd),
        WM_SETCURSOR => on_set_cursor(hwnd, msg, wp, lp),
        WM_MOUSEWHEEL => on_wheel(hwnd, wp),
        WM_LBUTTONDOWN => on_lbutton_down(hwnd, lx, ly),
        WM_LBUTTONUP => on_lbutton_up(hwnd, lx, ly),
        // клавиатура: Tab и стрелки ходят по элементам, Enter и пробел нажимают, Esc закрывает окно
        WM_KEYDOWN if on_key_down(hwnd, wp, lp) => 0,
        // клавишу отпустили — если стрелками двигали ползунок, его значение пора сохранить
        WM_KEYUP => {
            save_slider();
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        // окно снова получило клавиатуру (вернулись из другой программы): если фокус стоял на поле
        // города — курсор возвращается в поле
        WM_SETFOCUS => {
            sync_edit_focus(hwnd);
            0
        }
        // клавиатура ушла (в поле города или в другую программу): отпускания клавиши можем не увидеть
        WM_KILLFOCUS => {
            save_slider();
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_FRAME => on_frame(hwnd),
        WM_TIMER => {
            if wp == T_REFRESH {
                on_refresh_timer(hwnd);
            }
            0
        }
        // окно тянут за край или разворачивают — перерисовать целиком (буфер кадра пересоздастся сам)
        WM_SIZE => {
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }
        // меньше этого размера разметка не помещается (меню слева + колонка настроек)
        WM_GETMINMAXINFO => on_min_max(hwnd, lp as *mut MINMAXINFO),
        WM_DPICHANGED if lp == 0 => 0, // настоящее сообщение всегда несёт прямоугольник окна
        WM_DPICHANGED => on_dpi_changed(hwnd, wp, lp),
        WM_DESTROY => on_destroy(hwnd),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Снимок данных программы для одного кадра. Берётся заранее, чтобы не держать два «замка» сразу
/// (состояние программы и состояние окна). None — программа сейчас занята.
fn snapshot() -> Option<Snap> {
    with_app(|a| Snap {
        cfg: a.cfg.clone(),
        status_failed: a.status().is_error(),
        status: a.status().text().to_string(),
        current: a.current().to_vec(),
        last_change: a.last_change(),
        cache: a.cache().to_path_buf(),
        autostart: autostart_cached(),
        weather: a.weather().cloned(),
        weather_status: a.weather_status().to_string(),
        weather_busy: a.weather_busy(),
        videos: a
            .videos()
            .iter()
            .take(VPICK_MAX)
            .map(|v| (v.title.clone(), v.path.to_string_lossy() == a.cfg.video.trim(), v.we))
            .collect(),
        videos_total: a.videos().len(),
        update: a.update_view(),
        live: a.live_health(),
        fav_count: a.fav_count(),
        ban_count: a.ban_count(),
        cur_fav: a.current_is_fav(),
        can_undo: a.can_undo_ban(),
        hotkeys_ok: a.hotkeys_ok(),
        mon_favs: a
            .mon_walls()
            .iter()
            .map(|m| m.file.as_ref().map(|p| a.is_fav(p)).unwrap_or(false))
            .collect(),
        per_mon: a.per_monitor(),
    })
}

/// Что в окне устарело с прошлого кадра. None — перерисовать всё окно; Some — только эти места
/// (пустой список — ничего не менялось, рисовать нечего).
/// shown — что показал прошлый кадр; changed — данные программы с тех пор стали другими;
/// mem — память сейчас (десятые доли МБ); autostart и next_min — автозапуск и минуты до смены
/// обоев сейчас (None — узнать не удалось или считать нечего).
fn stale(shown: &Shown, changed: bool, mem: u32, autostart: Option<bool>, next_min: Option<u64>) -> Option<Vec<RECT>> {
    // прошлый кадр был без данных программы («Загрузка…») или данные стали другими — рисуем целиком
    if shown.loading || changed {
        return None;
    }
    let mut out = Vec::new();
    if mem != shown.mem {
        out.extend(shown.mem_pill);
        out.extend(shown.mem_line);
    }
    if let (Some((was, at)), Some(now)) = (shown.autostart, autostart) {
        if was != now {
            out.push(at); // автозапуск переключили снаружи (в «Параметрах» или диспетчере задач)
        }
    }
    if let (Some((was, at)), Some(now)) = (shown.next_min, next_min) {
        if was != now {
            out.push(at);
        }
    }
    Some(out)
}

/// Таймер окна (раз в 2 с): перерисовать то, что с прошлого кадра устарело. Раньше окно раз в 2 с
/// перерисовывалось целиком, даже когда на нём ничего не менялось. Теперь сверяем то, что кадр
/// показал, с настоящим: данные программы стали другими (например, пришла ошибка смены обоев) —
/// рисуем всё; поменялась только цифра памяти, минуты до смены обоев или автозапуск — только их места.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
// Указатели на RECT — на элементы локального списка, живого до конца цикла.
unsafe fn on_refresh_timer(hwnd: HWND) {
    SetTimer(hwnd, T_REFRESH, 2000, None);
    if IsIconic(hwnd) != 0 {
        return; // свёрнутое окно не рисуется — и сверять нечего
    }
    let now = snapshot(); // None — программа на миг занята: сверим в следующий раз
    let Some((shown, changed)) = UI.with(|u| {
        u.borrow().as_ref().map(|st| {
            let changed = match (&st.last_snap, &now) {
                (Some(was), Some(now)) => !was.same_as(now),
                _ => false,
            };
            (st.shown, changed)
        })
    }) else {
        return;
    };
    let autostart = now.as_ref().map(|sn| sn.autostart);
    let next_min = now.as_ref().and_then(|sn| minutes_left(&sn.cfg, sn.last_change, util::now_unix()));
    match stale(&shown, changed, memory_tenths(), autostart, next_min) {
        None => {
            InvalidateRect(hwnd, std::ptr::null(), 0);
        }
        Some(rects) => {
            for r in &rects {
                InvalidateRect(hwnd, r, 0);
            }
        }
    }
}

/// WM_PAINT: нарисовать кадр и поставить поле ввода города на место.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
// PAINTSTRUCT — простая структура, её заполняет BeginPaint.
unsafe fn on_paint(hwnd: HWND) -> LRESULT {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let snap = snapshot();
    let loading = snap.is_none();
    UI.with(|u| {
        if let Some(st) = u.borrow_mut().as_mut() {
            paint(st, hdc, snap.as_ref());
            // по чему нарисован кадр — с этим таймер будет сверять новые данные программы
            st.last_snap = snap;
        }
    });
    EndPaint(hwnd, &ps);
    // язык интерфейса сменили, пока окно открыто (в окне, в меню трея или в config.ini) — заголовок следом
    let en = crate::i18n::en();
    let stale = UI.with(|u| {
        u.borrow_mut()
            .as_mut()
            .map(|st| std::mem::replace(&mut st.title_en, en) != en)
            .unwrap_or(false)
    });
    if stale {
        SetWindowTextW(hwnd, title().as_ptr());
    }
    // кадр пересоздал шрифты (сменился масштаб экрана или «Размер текста») — новый шрифт полю ввода
    // города: прежний уже удалён
    let new_font = UI.with(|u| {
        u.borrow_mut()
            .as_mut()
            .and_then(|st| std::mem::take(&mut st.fonts_new).then(|| (st.edit, st.fonts.get(F::Body))))
    });
    if let Some((edit, font)) = new_font {
        if !edit.is_null() {
            SendMessageW(edit, WM_SETFONT, font as usize, 1);
        }
    }
    // поле ввода города двигаем уже после рисования (и уже не держа UI)
    let edit_state = UI.with(|u| u.borrow().as_ref().map(|st| (st.edit, st.edit_rect)));
    if let Some((edit, edit_rect)) = edit_state {
        if !place_edit(hwnd, edit, edit_rect) {
            return 0;
        }
        // фокус клавиатуры на поле города, а оно только что показалось (доехала прокрутка) — курсор в него
        sync_edit_focus(hwnd);
    }
    if loading {
        SetTimer(hwnd, T_REFRESH, 200, None);
    }
    0
}

/// WM_CTLCOLOREDIT: цвета поля ввода под тему окна; возвращает кисть его фона.
// SAFETY: hdc — контекст поля ввода, который Windows передала в сообщении; старая кисть удаляется
// один раз — в тот момент, когда её заменяет новая.
unsafe fn on_ctlcolor_edit(hdc: HDC) -> LRESULT {
    // поле лежит на «таблетке» цвета фона окна
    let c = bg() & 0xFF_FFFF;
    let cref = ((c >> 16) & 0xFF) | (c & 0xFF00) | ((c & 0xFF) << 16);
    let brush = EDIT_BRUSH.with(|b| {
        let (old, col) = b.get();
        if old.is_null() || col != cref {
            if !old.is_null() {
                DeleteObject(old as _);
            }
            let nb = CreateSolidBrush(cref);
            b.set((nb, cref));
            nb
        } else {
            old
        }
    });
    SetTextColor(hdc, t_main());
    SetBkColor(hdc, cref);
    brush as LRESULT
}

/// WM_SETTINGCHANGE, WM_SYSCOLORCHANGE, WM_THEMECHANGED: в Windows могли поменять светлый/тёмный
/// режим, высокую контрастность, размер текста или анимации — перечитываем и перерисовываемся.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
unsafe fn on_setting_change(hwnd: HWND) -> LRESULT {
    access::forget(); // следующий кадр спросит настройки Windows заново
    if with_app(|_| ()).is_some() {
        apply_titlebar(hwnd);
    }
    InvalidateRect(hwnd, std::ptr::null(), 0);
    0
}

/// WM_SETCURSOR: над элементом, который можно нажать, — «рука», иначе обычная стрелка.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
unsafe fn on_set_cursor(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let over = UI.with(|u| u.borrow().as_ref().map(|s| s.hover != 0).unwrap_or(false));
    if (lp & 0xFFFF) as u32 == HTCLIENT {
        SetCursor(LoadCursorW(std::ptr::null_mut(), if over { IDC_HAND } else { IDC_ARROW }));
        return 1;
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// WM_GETMINMAXINFO: наименьший размер окна (760×480 при 100 %).
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
// mmi — указатель из lParam сообщения: его даёт Windows и он верен на время обработки; null проверяется.
unsafe fn on_min_max(hwnd: HWND, mmi: *mut MINMAXINFO) -> LRESULT {
    if !mmi.is_null() {
        let dpi = windows_sys::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96);
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 760 * dpi as i32 / 96,
            bottom: 480 * dpi as i32 / 96,
        };
        windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, 0, 0, dpi);
        (*mmi).ptMinTrackSize = POINT {
            x: r.right - r.left,
            y: r.bottom - r.top,
        };
    }
    0
}

/// WM_DPICHANGED: окно переехало на экран с другим масштабом — новые шрифты, размер и миниатюры.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
// lp — указатель на RECT с новым местом окна: его даёт Windows; пустой (0) отсеян в оконной процедуре.
unsafe fn on_dpi_changed(hwnd: HWND, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let dpi = (wp & 0xFFFF) as u32;
    UI.with(|u| {
        if let Some(st) = u.borrow_mut().as_mut() {
            // шрифты под новый масштаб создаст ближайший кадр (он же учтёт «Размер текста»)
            // и после него поле ввода города получит новый шрифт
            st.dpi_s = dpi as f32 / 96.0;
            st.thumbs.clear();
            st.preview = None;
        }
    });
    let r = &*(lp as *const RECT);
    SetWindowPos(
        hwnd,
        std::ptr::null_mut(),
        r.left,
        r.top,
        r.right - r.left,
        r.bottom - r.top,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
    InvalidateRect(hwnd, std::ptr::null(), 0);
    0
}

/// WM_DESTROY: запомнить место окна, остановить анимацию, записать замеры и освободить всё, что держало окно.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
// Буфер кадра разбирается в том же порядке, в каком собран, и ровно один раз (состояние окна забирается через take).
unsafe fn on_destroy(hwnd: HWND) -> LRESULT {
    save_placement(hwnd);
    KillTimer(hwnd, T_REFRESH);
    end_drag(); // закрыли посреди перетаскивания ползунка — значение не теряем
    save_slider(); // и посреди движения стрелками — тоже
    ANIM_RUN.store(false, std::sync::atomic::Ordering::SeqCst);
    FRAME_PENDING.store(false, std::sync::atomic::Ordering::SeqCst);
    if let Some(gaps) = UI.with(|u| u.borrow().as_ref().map(|s| s.gaps)) {
        if gaps.frames > 0 {
            util::log(&format!(
                "анимация: {} кадров, промежуток в среднем {:.1} мс, рывков (>25 мс): {}",
                gaps.frames,
                gaps.total_us as f64 / gaps.frames as f64 / 1000.0,
                gaps.slow
            ));
        }
    }
    PAINT_STATS.with(|s| {
        let (n, sum, max) = s.get();
        if n > 0 {
            util::log(&format!(
                "окно настроек: {} кадров, в среднем {:.1} мс, худший {:.1} мс",
                n,
                sum as f64 / n as f64 / 1000.0,
                max as f64 / 1000.0
            ));
        }
        s.set((0, 0, 0));
    });
    UI.with(|u| {
        if let Some(st) = u.borrow_mut().take() {
            if let Some(b) = st.buf {
                SelectObject(b.dc, b.old);
                DeleteObject(b.bmp as _);
                DeleteDC(b.dc);
            }
        }
    });
    UI_HWND.with(|c| c.set(std::ptr::null_mut()));
    crate::clock::set_settings_window_open(false);
    // память вернём системе чуть позже, когда окно полностью уйдёт
    match with_app(|a| a.hwnd()) {
        Some(main) => {
            SetTimer(main, T_TRIM, 1000, None);
        }
        None => util::log("окно настроек: не удалось запланировать очистку памяти"),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(left: i32, top: i32) -> RECT {
        RECT {
            left,
            top,
            right: left + 100,
            bottom: top + 20,
        }
    }

    /// Прошлый кадр: раздел «Прочее» — цифра памяти в меню и в карточке, переключатель автозапуска.
    fn shown() -> Shown {
        Shown {
            loading: false,
            mem: 123,
            mem_pill: Some(at(0, 600)),
            mem_line: Some(at(270, 400)),
            autostart: Some((true, at(252, 100))),
            next_min: None,
        }
    }

    fn tops(rects: Option<Vec<RECT>>) -> Vec<i32> {
        rects.expect("перерисовка по частям").iter().map(|r| r.top).collect()
    }

    #[test]
    fn nothing_changed_means_nothing_to_repaint() {
        // раньше окно каждые 2 секунды перерисовывалось целиком, даже когда на нём ничего не менялось
        assert_eq!(tops(stale(&shown(), false, 123, Some(true), None)), Vec::<i32>::new());
        // программа занята и ничего не сказала (None) — тоже не повод рисовать
        assert_eq!(tops(stale(&shown(), false, 123, None, None)), Vec::<i32>::new());
    }

    #[test]
    fn only_the_changed_places_are_repainted() {
        // память: обе её цифры — в меню и в карточке
        assert_eq!(tops(stale(&shown(), false, 124, Some(true), None)), vec![600, 400]);
        // автозапуск переключили снаружи — строка переключателя
        assert_eq!(tops(stale(&shown(), false, 123, Some(false), None)), vec![100]);
        // всё сразу
        assert_eq!(tops(stale(&shown(), false, 99, Some(false), None)), vec![600, 400, 100]);
        // другой раздел: цифра памяти только в меню, переключателя автозапуска в кадре нет
        let other = Shown {
            mem_line: None,
            autostart: None,
            ..shown()
        };
        assert_eq!(tops(stale(&other, false, 124, Some(false), None)), vec![600]);
    }

    #[test]
    fn minutes_until_the_next_wallpaper_are_watched_on_their_page() {
        let walls = Shown {
            autostart: None,
            mem_line: None,
            next_min: Some((5, at(560, 90))),
            ..shown()
        };
        assert_eq!(tops(stale(&walls, false, 123, None, Some(5))), Vec::<i32>::new());
        assert_eq!(tops(stale(&walls, false, 123, None, Some(4))), vec![90]);
        // автосмену поставили на паузу — это уже другие данные программы (changed), а не минуты
        assert_eq!(tops(stale(&walls, false, 123, None, None)), Vec::<i32>::new());
    }

    #[test]
    fn whole_window_is_repainted_only_when_it_has_to_be() {
        // прошлый кадр был без данных программы («Загрузка…»)
        let loading = Shown { loading: true, ..shown() };
        assert!(stale(&loading, false, 123, Some(true), None).is_none());
        // данные программы стали другими: пришла ошибка, погода, запустились живые обои…
        assert!(stale(&shown(), true, 123, Some(true), None).is_none());
        // окна ещё не рисовали — сверять не с чем
        assert_eq!(tops(stale(&Shown::NOTHING, false, 0, None, None)), Vec::<i32>::new());
    }
}
