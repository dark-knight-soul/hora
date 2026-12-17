// Город для погоды: обычное поле ввода Windows поверх нарисованной рамки и поиск в фоновом потоке.
use super::keys::{hide_ring, on_edit_focused, on_edit_key};
use super::{F, UI, WM_SEARCH, WM_SEARCH_DONE};
use crate::app::with_app;
use crate::i18n::tr;
use crate::util::{self, wide};
use crate::weather;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::{InvalidateRect, ScreenToClient};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// Старая оконная процедура поля ввода (мы перехватываем Enter и клавиши перехода, остальное отдаём ей).
static EDIT_OLD_PROC: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

// SAFETY: оконная процедура поля ввода — её зовёт только Windows с настоящими параметрами сообщения.
// В EDIT_OLD_PROC лежит адрес прежней процедуры поля: create_edit записывает его сразу после подмены,
// в том же потоке, до любого сообщения. WNDPROC — это Option<указатель на функцию> того же размера,
// что isize, и ноль в нём означает None, поэтому transmute из isize корректен при любом значении.
unsafe extern "system" fn edit_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_CHAR && (wp == 13 || wp == 10) {
        PostMessageW(GetParent(hwnd), WM_SEARCH, 0, 0);
        return 0; // без системного «бип»
    }
    match msg {
        // Tab, Esc, листание разделов, прокрутка и стрелка вниз к найденным городам — дело окна
        WM_KEYDOWN if on_edit_key(GetParent(hwnd), wp, lp) => return 0,
        // символы Tab (9) и Esc (27) от уже разобранных клавиш полю не нужны — без «бип»
        WM_CHAR if wp == 9 || wp == 27 => return 0,
        // курсор встал в поле (Tab или мышь) — окно запоминает, что фокус здесь
        WM_SETFOCUS => on_edit_focused(GetParent(hwnd)),
        // щелчок по полю — действие мышью: рамка фокуса клавиатуры гаснет
        WM_LBUTTONDOWN => hide_ring(GetParent(hwnd)),
        _ => {}
    }
    let old: WNDPROC = std::mem::transmute::<isize, WNDPROC>(EDIT_OLD_PROC.load(std::sync::atomic::Ordering::Relaxed));
    CallWindowProcW(old, hwnd, msg, wp, lp)
}

/// Создаёт поле ввода города (спрятанным) и перехватывает в нём Enter.
// SAFETY: parent — живое окно настроек, вызов из его потока; строки живут до конца своих вызовов.
pub(super) unsafe fn create_edit(parent: HWND) {
    let edit = CreateWindowExW(
        0,
        wide("EDIT").as_ptr(),
        wide("").as_ptr(),
        WS_CHILD | WS_TABSTOP | (ES_AUTOHSCROLL as u32),
        0,
        0,
        10,
        10,
        parent,
        std::ptr::null_mut(),
        GetModuleHandleW(std::ptr::null()),
        std::ptr::null(),
    );
    if edit.is_null() {
        return;
    }
    let old = SetWindowLongPtrW(edit, GWLP_WNDPROC, edit_proc as *const () as usize as isize);
    EDIT_OLD_PROC.store(old, std::sync::atomic::Ordering::Relaxed);
    SendMessageW(edit, 0x00C5, 80, 0); // EM_LIMITTEXT — не больше 80 символов
    let font = UI.with(|u| {
        u.borrow_mut().as_mut().map(|st| {
            st.edit = edit;
            st.fonts.get(F::Body)
        })
    });
    if let Some(font) = font {
        SendMessageW(edit, WM_SETFONT, font as usize, 1);
    }
}

/// Ищет город по тексту из поля ввода (в фоновом потоке).
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
// GetWindowTextW пишет не больше buf.len() символов. PostMessageW из фонового потока допустим:
// для уже закрытого окна он вернёт 0, и посылку мы забираем обратно.
pub(super) unsafe fn start_search(hwnd: HWND) {
    let (edit, busy) = UI.with(|u| {
        u.borrow()
            .as_ref()
            .map(|s| (s.edit, s.search_busy))
            .unwrap_or((std::ptr::null_mut(), true))
    });
    if edit.is_null() || busy {
        return;
    }
    let mut buf = [0u16; 100];
    let n = GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32);
    let query = String::from_utf16_lossy(&buf[..n.max(0) as usize]).trim().to_string();
    if query.is_empty() {
        // нажали «Найти» с пустым полем — раньше не происходило ничего, будто кнопка сломана
        UI.with(|u| {
            if let Some(st) = u.borrow_mut().as_mut() {
                st.search_status = tr("Сначала напишите название города").into();
                st.search_failed = false;
                st.results.clear();
            }
        });
        InvalidateRect(hwnd, std::ptr::null(), 0);
        return;
    }
    let lang = with_app(|a| a.cfg.lang).unwrap_or_default();
    UI.with(|u| {
        if let Some(st) = u.borrow_mut().as_mut() {
            st.search_busy = true;
            st.search_status = tr("Ищу…").into();
            st.search_failed = false;
            st.results.clear();
        }
    });
    let h = hwnd as usize;
    let spawned = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
        let r = util::parcel_new(weather::search(&query, lang));
        if PostMessageW(h as HWND, WM_SEARCH_DONE, 0, r) == 0 {
            drop(util::parcel_take::<Result<Vec<weather::City>, String>>(r)); // окно настроек уже закрыто
        }
    });
    if spawned.is_err() {
        UI.with(|u| {
            if let Some(st) = u.borrow_mut().as_mut() {
                st.search_busy = false;
                st.search_status = tr("Не удалось начать поиск").into();
                st.search_failed = true;
            }
        });
    }
    InvalidateRect(hwnd, std::ptr::null(), 0);
}

/// Выбран город из найденных: запоминаем его и сразу загружаем погоду.
pub(super) fn pick_city(c: &weather::City) {
    let label = c.label();
    let (lat, lon) = (c.lat, c.lon);
    with_app(|a| {
        let old = a.cfg.clone();
        a.cfg.weather_city = label;
        a.cfg.weather_lat = lat;
        a.cfg.weather_lon = lon;
        a.cfg.weather = true;
        a.save_cfg();
        a.apply_cfg(&old);
    });
}

/// Ставит поле ввода города туда, где кадр нарисовал для него рамку (None — прячет).
/// Возвращает false, если поля нет вовсе (не создалось).
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
// edit — поле, созданное create_edit, или null (проверяется первым делом).
pub(super) unsafe fn place_edit(hwnd: HWND, edit: HWND, edit_rect: Option<RECT>) -> bool {
    if edit.is_null() {
        return false;
    }
    match edit_rect {
        Some(r) => {
            let mut cur = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            GetWindowRect(edit, &mut cur);
            let mut pt = POINT { x: cur.left, y: cur.top };
            ScreenToClient(hwnd, &mut pt);
            if pt.x != r.left || pt.y != r.top || cur.right - cur.left != r.right - r.left {
                SetWindowPos(
                    edit,
                    std::ptr::null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            if IsWindowVisible(edit) == 0 {
                ShowWindow(edit, SW_SHOWNOACTIVATE);
            }
        }
        None => {
            if IsWindowVisible(edit) != 0 {
                // курсор стоял в поле — клавиатуру возвращаем окну: в спрятанное поле клавиши
                // пропадали бы, и Tab с Esc перестали бы работать. Сначала прячем, потом
                // возвращаем: пока поле видно, окно само отдало бы ему клавиатуру обратно
                // (см. sync_edit_focus)
                let had_focus = GetFocus() == edit;
                ShowWindow(edit, SW_HIDE);
                if had_focus && GetFocus() != hwnd {
                    SetFocus(hwnd);
                }
            }
        }
    }
    true
}

/// Пришли результаты поиска города (WM_SEARCH_DONE): показать варианты или объяснить, что не вышло.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
// lp не разыменовывается напрямую: посылку принимаем, только если сами её выдали (util::parcel_take).
pub(super) unsafe fn on_search_done(hwnd: HWND, lp: LPARAM) -> LRESULT {
    let Some(r) = util::parcel_take::<Result<Vec<weather::City>, String>>(lp) else {
        return 0; // не наша посылка (поддельное сообщение)
    };
    UI.with(|u| {
        if let Some(st) = u.borrow_mut().as_mut() {
            st.search_busy = false;
            st.search_failed = r.is_err();
            match r {
                Ok(list) if list.is_empty() => {
                    st.search_status = tr("Ничего не нашлось — попробуйте написать иначе").into();
                    st.results.clear();
                }
                Ok(list) => {
                    st.search_status = tr("Выберите город:").into();
                    st.results = list;
                }
                Err(e) => {
                    st.search_status = if crate::i18n::en() {
                        format!("Search failed: {e}")
                    } else {
                        format!("Не удалось найти: {e}")
                    };
                    st.results.clear();
                }
            }
        }
    });
    InvalidateRect(hwnd, std::ptr::null(), 0);
    0
}
