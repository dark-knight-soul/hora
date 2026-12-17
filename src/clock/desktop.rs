// Встраивание в рабочий стол: окно часов кладётся между картинкой обоев и иконками.
use crate::util::wide;
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Host {
    /// Windows 11 24H2+: слой обоев (WorkerW) лежит внутри Progman
    Raised {
        progman: HWND,
        defview: HWND,
    },
    /// Старая схема: отдельное окно WorkerW позади иконок
    Classic {
        workerw: HWND,
    },
    None,
}

/// Шаг перебора окон: ищем окно, внутри которого лежат иконки; слой обоев (WorkerW) — следующий за ним.
// SAFETY: вызывает только EnumWindows из find_host; lp — адрес локальной переменной HWND оттуда же,
// она жива всё время перебора, и кроме нас в неё никто не пишет.
unsafe extern "system" fn enum_find(hwnd: HWND, lp: LPARAM) -> BOOL {
    let view = FindWindowExW(hwnd, std::ptr::null_mut(), wide("SHELLDLL_DefView").as_ptr(), std::ptr::null());
    if !view.is_null() {
        let ww = FindWindowExW(std::ptr::null_mut(), hwnd, wide("WorkerW").as_ptr(), std::ptr::null());
        if !ww.is_null() {
            *(lp as *mut HWND) = ww;
            return 0;
        }
    }
    1
}

/// Ищет, куда встроить окно часов, и просит Explorer подготовить для этого слой.
pub(super) fn find_host() -> Host {
    // SAFETY: имена классов — строки UTF-16 с нулём, живут до конца своего вызова; res и ww — локальные
    // переменные, живые во время вызовов; чужим окнам отправляем только сообщения без указателей
    unsafe {
        let progman = FindWindowW(wide("Progman").as_ptr(), std::ptr::null());
        if progman.is_null() {
            return Host::None;
        }
        // просим Explorer создать отдельный слой под обоями
        let mut res: usize = 0;
        SendMessageTimeoutW(progman, 0x052C, 0xD, 0x1, SMTO_NORMAL, 1000, &mut res);
        SendMessageTimeoutW(progman, 0x052C, 0, 0, SMTO_NORMAL, 1000, &mut res);
        let inner = FindWindowExW(progman, std::ptr::null_mut(), wide("WorkerW").as_ptr(), std::ptr::null());
        if !inner.is_null() {
            let defview = FindWindowExW(progman, std::ptr::null_mut(), wide("SHELLDLL_DefView").as_ptr(), std::ptr::null());
            return Host::Raised { progman, defview };
        }
        let mut ww: HWND = std::ptr::null_mut();
        EnumWindows(Some(enum_find), &mut ww as *mut HWND as LPARAM);
        if !ww.is_null() {
            return Host::Classic { workerw: ww };
        }
        Host::None
    }
}

/// Окно часов стоит сразу под иконками (между ним и иконками — только другие наши окна)?
// SAFETY: указателей функция не разыменовывает; GetWindow сам проверяет окно и для закрытого вернёт пусто.
// Помечена unsafe только из-за вызова Win32 — вызывать можно с любыми значениями.
pub(super) unsafe fn right_below(defview: HWND, hwnd: HWND, ours: &[HWND]) -> bool {
    let mut w = GetWindow(defview, GW_HWNDNEXT);
    while !w.is_null() {
        if w == hwnd {
            return true;
        }
        if !ours.contains(&w) {
            return false;
        }
        w = GetWindow(w, GW_HWNDNEXT);
    }
    false
}
