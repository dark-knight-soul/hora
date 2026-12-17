// Память о месте окна настроек: размер, положение и «развёрнуто ли» — между запусками.
use super::access;
use crate::{clock, util};
use std::path::PathBuf;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{MonitorFromRect, MONITOR_DEFAULTTONULL};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Где окно настроек было в прошлый раз: cache\window.txt — «лево верх право низ развёрнуто dpi»
/// и, если в Windows увеличен «Размер текста», седьмым числом — его проценты.
fn placement_path() -> PathBuf {
    util::app_dir().join("cache").join("window.txt")
}

/// Строка для window.txt: «лево верх право низ развёрнуто dpi» и, если «Размер текста» в Windows
/// не обычный (text_pct не 100), — седьмым числом его проценты. При обычном размере строка та же,
/// что и раньше.
fn format_placement(r: &RECT, maximized: bool, dpi: u32, text_pct: u32) -> String {
    let base = format!("{} {} {} {} {} {}", r.left, r.top, r.right, r.bottom, maximized as u8, dpi);
    if text_pct == 100 {
        base
    } else {
        format!("{base} {text_pct}")
    }
}

/// Разбирает строку из window.txt: (место окна, «было развёрнуто»). None — запись не годится:
/// в ней не шесть-семь чисел, масштаб экрана или «Размер текста» с тех пор сменились (окну нужен
/// другой размер) или окно меньше минимума.
fn parse_placement(t: &str, dpi: u32, text_pct: u32) -> Option<(RECT, bool)> {
    let v: Vec<i32> = t.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    if !(v.len() == 6 || v.len() == 7) || v[5] as u32 != dpi {
        return None;
    }
    // шесть чисел — запись при обычном размере текста
    if v.get(6).copied().unwrap_or(100) != text_pct as i32 {
        return None;
    }
    let r = RECT {
        left: v[0],
        top: v[1],
        right: v[2],
        bottom: v[3],
    };
    // checked_sub: в испорченном файле числа могут быть любыми — переполнение считаем негодной записью
    let (w, h) = (r.right.checked_sub(r.left)?, r.bottom.checked_sub(r.top)?);
    let s = dpi as i32;
    if w < 600 * s / 96 || h < 400 * s / 96 {
        return None;
    }
    Some((r, v[4] != 0))
}

/// Запомнить размер, место и «развёрнуто ли» окно настроек (при закрытии).
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
// WINDOWPLACEMENT — простая структура из чисел: нули для неё корректны, length выставлен.
pub(super) unsafe fn save_placement(hwnd: HWND) {
    let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
    wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
    if GetWindowPlacement(hwnd, &mut wp) == 0 {
        return;
    }
    let r = wp.rcNormalPosition;
    let max = wp.showCmd == SW_SHOWMAXIMIZED as u32 || (IsIconic(hwnd) != 0 && wp.flags & WPF_RESTORETOMAXIMIZED != 0);
    let dpi = windows_sys::Win32::UI::HiDpi::GetDpiForWindow(hwnd);
    let _ = std::fs::write(placement_path(), format_placement(&r, max, dpi, text_percent()));
}

/// Вернуть окно туда, где оно было. Только если тот экран на месте и масштаб тот же
/// (иначе остаётся обычный размер по центру). Возвращает «было развёрнуто».
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
// WINDOWPLACEMENT — простая структура из чисел: нули для неё корректны, length выставлен.
pub(super) unsafe fn restore_placement(hwnd: HWND, dpi: u32) -> bool {
    let Ok(t) = std::fs::read_to_string(placement_path()) else {
        return false;
    };
    let Some((r, maximized)) = parse_placement(&t, dpi, text_percent()) else {
        return false;
    };
    // окно целиком за пределами экранов (монитор отключили) — не восстанавливаем
    if MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_null() {
        return false;
    }
    let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
    wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
    wp.showCmd = SW_HIDE as u32; // показываем позже обычным ShowWindow
    wp.rcNormalPosition = r;
    SetWindowPlacement(hwnd, &wp);
    maximized
}

/// «Размер текста» из специальных возможностей Windows, в процентах (100…225).
fn text_percent() -> u32 {
    (access::get().text * 100.0).round() as u32
}

/// Размер нового окна вместе с рамкой. dpi_s — масштаб экрана, text — «Размер текста» (1.0 — обычный),
/// frame — сколько рамка и заголовок добавляют к содержимому, work — рабочая область экрана.
/// Обычно это 960×660 (при 100 %) плюс рамка. С крупным текстом окно во столько же раз больше —
/// иначе увеличенному содержимому было бы тесно, — но не больше экрана и не меньше обычного.
fn default_size(dpi_s: f32, text: f32, frame: (i32, i32), work: (i32, i32)) -> (i32, i32) {
    let usual = ((960.0 * dpi_s) as i32 + frame.0, (660.0 * dpi_s) as i32 + frame.1);
    if text <= 1.0 {
        return usual;
    }
    let big = ((960.0 * dpi_s * text) as i32 + frame.0, (660.0 * dpi_s * text) as i32 + frame.1);
    (big.0.min(work.0).max(usual.0), big.1.min(work.1).max(usual.1))
}

/// Ставит размер окна под DPI (и «Размер текста») и центрирует его на основном мониторе.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура). Все указатели — на локальные переменные.
pub(super) unsafe fn resize_for_dpi(hwnd: HWND, dpi: u32) {
    // сколько рамка и заголовок добавляют к размеру содержимого
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, 0, 0, dpi);
    let frame = (r.right - r.left, r.bottom - r.top);
    let (_, work) = clock::primary_monitor();
    let (w, h) = default_size(
        dpi as f32 / 96.0,
        access::get().text,
        frame,
        (work.right - work.left, work.bottom - work.top),
    );
    let x = work.left + ((work.right - work.left) - w) / 2;
    let y = work.top + ((work.bottom - work.top) - h) / 2;
    SetWindowPos(hwnd, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(a: &RECT, b: &RECT) -> bool {
        (a.left, a.top, a.right, a.bottom) == (b.left, b.top, b.right, b.bottom)
    }

    #[test]
    fn saved_placement_reads_back() {
        let r = RECT {
            left: -1200,
            top: 40,
            right: -200,
            bottom: 760,
        };
        for maximized in [false, true] {
            let line = format_placement(&r, maximized, 96, 100);
            let (back, max) = parse_placement(&line, 96, 100).expect("только что записанное читается");
            assert!(same(&back, &r));
            assert_eq!(max, maximized);
        }
        assert_eq!(format_placement(&r, true, 144, 100), "-1200 40 -200 760 1 144");
        assert_eq!(
            format_placement(
                &RECT {
                    left: 1,
                    top: 2,
                    right: 3,
                    bottom: 4
                },
                false,
                96,
                100
            ),
            "1 2 3 4 0 96"
        );
    }

    #[test]
    fn placement_remembers_the_text_size_it_was_saved_at() {
        let r = RECT {
            left: 10,
            top: 20,
            right: 1450,
            bottom: 1010,
        };
        // обычный размер текста — строка прежняя, из шести чисел
        assert_eq!(format_placement(&r, false, 96, 100), "10 20 1450 1010 0 96");
        // крупный текст — седьмым числом проценты
        let line = format_placement(&r, false, 96, 150);
        assert_eq!(line, "10 20 1450 1010 0 96 150");
        assert!(parse_placement(&line, 96, 150).is_some());
        // «Размер текста» с тех пор сменили — окну нужен другой размер, запись не годится
        assert!(parse_placement(&line, 96, 100).is_none());
        assert!(parse_placement(&line, 96, 225).is_none());
        // запись из шести чисел сделана при обычном размере
        assert!(parse_placement("10 20 1450 1010 0 96", 96, 100).is_some());
        assert!(parse_placement("10 20 1450 1010 0 96", 96, 150).is_none());
    }

    #[test]
    fn new_window_grows_with_the_text_size_but_fits_the_screen() {
        let frame = (16, 39);
        let work = (1920, 1040);
        // обычный текст: 960×660 плюс рамка — как было всегда, какой бы ни был экран
        assert_eq!(default_size(1.0, 1.0, frame, work), (976, 699));
        assert_eq!(default_size(1.5, 1.0, frame, work), (1456, 1029));
        assert_eq!(
            default_size(1.0, 1.0, frame, (800, 600)),
            (976, 699),
            "при 100 % ничего не меняется"
        );
        // текст 150 %: окно в полтора раза больше
        assert_eq!(default_size(1.0, 1.5, frame, work), (1456, 1029));
        // текст 225 %: упирается в экран
        assert_eq!(default_size(1.0, 2.25, frame, work), (1920, 1040));
        // маленький экран: не меньше обычного окна
        assert_eq!(default_size(1.0, 2.0, frame, (800, 600)), (976, 699));
    }

    #[test]
    fn placement_from_another_scale_is_ignored() {
        // масштаб экрана с тех пор сменили — размеры в точках уже не те
        let line = "100 100 1100 800 0 96";
        assert!(parse_placement(line, 96, 100).is_some());
        assert!(parse_placement(line, 120, 100).is_none());
        assert!(parse_placement(line, 144, 100).is_none());
    }

    #[test]
    fn too_small_window_is_ignored() {
        // минимум 600×400 при 100 % и пропорционально больше при крупном масштабе
        assert!(parse_placement("0 0 600 400 0 96", 96, 100).is_some());
        assert!(parse_placement("0 0 599 400 0 96", 96, 100).is_none());
        assert!(parse_placement("0 0 600 399 0 96", 96, 100).is_none());
        assert!(parse_placement("0 0 900 600 0 144", 144, 100).is_some());
        assert!(parse_placement("0 0 899 600 0 144", 144, 100).is_none());
        assert!(
            parse_placement("500 500 100 100 0 96", 96, 100).is_none(),
            "вывернутый прямоугольник"
        );
    }

    #[test]
    fn damaged_record_is_ignored() {
        for bad in [
            "",
            "   ",
            "1 2 3",
            "0 0 1000 700 0",
            "0 0 1000 700 0 96 7",
            "a b c d e f",
            "0 0 1000 x 0 96",
            "0;0;1000;700;0;96",
        ] {
            assert!(parse_placement(bad, 96, 100).is_none(), "строка «{bad}»");
        }
        // числа на краю диапазона не роняют программу переполнением
        assert!(parse_placement("-2147483648 0 2147483647 700 0 96", 96, 100).is_none());
        assert!(parse_placement("0 2147483647 1000 -2147483648 0 96", 96, 100).is_none());
        // лишние пробелы и перевод строки в конце — не помеха
        let (r, max) = parse_placement("  10  20   1010 720 1 96\r\n", 96, 100).unwrap();
        assert!(
            same(
                &r,
                &RECT {
                    left: 10,
                    top: 20,
                    right: 1010,
                    bottom: 720
                }
            ) && max
        );
    }
}
