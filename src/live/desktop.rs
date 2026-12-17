// Видно ли рабочий стол: заблокирован ли экран, работаем ли от батареи, какие мониторы закрыты окнами.
// Когда стола не видно, кадры живых обоев не рисуются.
use super::{MonWin, Rect4};

/// Прозрачные для мыши накладки (оверлеи игр, запись экрана) рабочий стол не закрывают.
/// `ex` — расширенный стиль окна (GWL_EXSTYLE).
fn is_overlay(ex: u32) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT};
    ex & WS_EX_TRANSPARENT != 0 || (ex & WS_EX_TOOLWINDOW != 0 && ex & WS_EX_LAYERED != 0)
}

/// Окна самого рабочего стола и панели задач — они стол не «закрывают».
fn is_shell_class(name: &str) -> bool {
    matches!(name, "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
}

/// Окно `win` закрывает монитор `mon` почти целиком? Порог — 85% площади монитора:
/// с запасом на панель задач у развёрнутых окон.
fn covers(win: Rect4, mon: Rect4) -> bool {
    // считаем в «широких» числах: даже с нелепо большими координатами окна расчёт не переполнится
    // (паника внутри перебора окон уронила бы весь процесс)
    let side = |a: i32, b: i32| (a as i128 - b as i128).max(0);
    let iw = side(win.2.min(mon.2), win.0.max(mon.0));
    let ih = side(win.3.min(mon.3), win.1.max(mon.1));
    let area = (side(mon.2, mon.0) * side(mon.3, mon.1)).max(1);
    iw * ih * 100 >= area * 85
}

/// Отмечает мониторы, которые закрыло окно класса `name`. Окна приходят сверху вниз, поэтому
/// у монитора остаётся первое (самое верхнее) закрывшее его окно.
fn mark_covered(out: &mut [Option<String>], mons: &[MonWin], win: Rect4, name: &str) {
    for (i, (_, m)) in mons.iter().enumerate() {
        if out[i].is_none() && covers(win, *m) {
            out[i] = Some(name.to_string());
        }
    }
}

/// Экран заблокирован или открыт защищённый рабочий стол (UAC) — у нас нет активного окна.
pub(super) fn screen_locked() -> bool {
    // SAFETY: функция без параметров
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow().is_null() }
}

/// Компьютер работает от батареи (не от сети)?
pub(super) fn on_battery() -> bool {
    // SAFETY: s — локальная структура верного типа; система заполняет только её
    unsafe {
        let mut s: windows_sys::Win32::System::Power::SYSTEM_POWER_STATUS = std::mem::zeroed();
        windows_sys::Win32::System::Power::GetSystemPowerStatus(&mut s) != 0 && s.ACLineStatus == 0
    }
}

/// Для каждого монитора: закрыт ли он почти целиком каким-то обычным окном
/// (развёрнутым, на весь экран, игрой). Тогда рисовать там кадры незачем. Возвращает класс окна.
pub(crate) fn covered_monitors(mons: &[MonWin]) -> Vec<Option<String>> {
    use windows_sys::core::BOOL as SBOOL;
    use windows_sys::Win32::Foundation::{HWND as SHWND, LPARAM, RECT as SRECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    struct Ctx<'a> {
        mons: &'a [MonWin],
        out: Vec<Option<String>>,
    }
    // SAFETY: вызывает только EnumWindows ниже; lp — адрес локального Ctx оттуда же, он жив всё время
    // перебора, и других ссылок на него в это время нет. Буферы cls, cloaked и r — локальные, их размеры
    // переданы верно (64 знака, 4 байта).
    unsafe extern "system" fn each(h: SHWND, lp: LPARAM) -> SBOOL {
        let c = &mut *(lp as *mut Ctx);
        if IsWindowVisible(h) == 0 || IsIconic(h) != 0 {
            return 1;
        }
        // невидимые «призрачные» окна Windows (спрятанные приложения из магазина) пропускаем
        let mut cloaked = 0u32;
        windows_sys::Win32::Graphics::Dwm::DwmGetWindowAttribute(h, 14, &mut cloaked as *mut u32 as *mut _, 4);
        if cloaked != 0 {
            return 1;
        }
        // прозрачные для мыши накладки (оверлеи игр, записи экрана) не закрывают стол
        if is_overlay(GetWindowLongW(h, GWL_EXSTYLE) as u32) {
            return 1;
        }
        let mut cls = [0u16; 64];
        let n = GetClassNameW(h, cls.as_mut_ptr(), 64).max(0) as usize;
        let name = String::from_utf16_lossy(&cls[..n]);
        if is_shell_class(&name) {
            return 1;
        }
        let mut r: SRECT = std::mem::zeroed();
        if GetWindowRect(h, &mut r) == 0 {
            return 1;
        }
        mark_covered(&mut c.out, c.mons, (r.left, r.top, r.right, r.bottom), &name);
        1
    }
    let mut c = Ctx {
        mons,
        out: vec![None; mons.len()],
    };
    // SAFETY: адрес c передаём в each; перебор заканчивается до возврата из вызова — c всё это время жив
    unsafe {
        EnumWindows(Some(each), &mut c as *mut Ctx as LPARAM);
    }
    c.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT};

    const MON: Rect4 = (0, 0, 1920, 1080);
    const LEFT: Rect4 = (-1920, 0, 0, 1080);

    #[test]
    fn overlays_do_not_cover() {
        // прозрачное для мыши окно
        assert!(is_overlay(WS_EX_TRANSPARENT));
        assert!(is_overlay(WS_EX_TRANSPARENT | WS_EX_TOPMOST));
        // служебное слоистое окно (счётчик кадров, рамка записи экрана)
        assert!(is_overlay(WS_EX_TOOLWINDOW | WS_EX_LAYERED));
        // по отдельности «служебное» и «слоистое» — обычные окна
        assert!(!is_overlay(WS_EX_TOOLWINDOW));
        assert!(!is_overlay(WS_EX_LAYERED));
        assert!(!is_overlay(0));
        assert!(!is_overlay(WS_EX_TOPMOST));
    }

    #[test]
    fn shell_windows_do_not_cover() {
        for name in ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"] {
            assert!(is_shell_class(name), "{name}");
        }
        for name in ["", "progman", "Chrome_WidgetWin_1", "CabinetWClass", "WorkerW2", "UnrealWindow"] {
            assert!(!is_shell_class(name), "{name}");
        }
    }

    #[test]
    fn window_covers_monitor() {
        // на весь экран и с запасом (развёрнутое окно вылезает на 8 точек за края)
        assert!(covers(MON, MON));
        assert!(covers((-8, -8, 1928, 1088), MON));
        // развёрнутое окно без панели задач (48 точек) — 95,6% площади
        assert!(covers((0, 0, 1920, 1032), MON));
        // порог — 85% площади: 918 строк из 1080 — ровно 85%, на строку меньше — уже нет
        assert!(covers((0, 0, 1920, 918), MON));
        assert!(!covers((0, 0, 1920, 917), MON));
        // окно на пол-экрана и маленькое окно
        assert!(!covers((0, 0, 960, 1080), MON));
        assert!(!covers((100, 100, 900, 700), MON));
    }

    #[test]
    fn window_on_other_monitor() {
        // окно целиком на соседнем мониторе этот не закрывает
        assert!(!covers(LEFT, MON));
        assert!(covers(LEFT, LEFT));
        // окно, растянутое на оба монитора, закрывает оба
        let both = (-1920, 0, 1920, 1080);
        assert!(covers(both, MON) && covers(both, LEFT));
        // окно в стороне и «вывернутое» окно — пересечения нет
        assert!(!covers((5000, 5000, 6000, 6000), MON));
        assert!(!covers((1000, 800, 200, 100), MON));
        // монитор нулевого размера не роняет расчёт
        assert!(!covers((0, 0, 0, 0), (0, 0, 0, 0)));
    }

    // очень большие координаты не переполняют расчёт площади
    #[test]
    fn huge_rectangles() {
        let all = (i32::MIN, i32::MIN, i32::MAX, i32::MAX);
        assert!(covers(all, MON));
        assert!(covers(all, all));
        assert!(!covers(MON, all));
        assert!(!covers((i32::MAX, i32::MAX, i32::MIN, i32::MIN), all));
    }

    #[test]
    fn topmost_window_wins() {
        let mons: [MonWin; 2] = [(1, MON), (2, LEFT)];
        let mut out = vec![None, None];
        // окна приходят сверху вниз: маленькое ничего не закрывает
        mark_covered(&mut out, &mons, (100, 100, 500, 400), "Notepad");
        assert_eq!(out, [None, None]);
        mark_covered(&mut out, &mons, (0, 0, 1920, 1080), "Game");
        assert_eq!(out, [Some("Game".to_string()), None]);
        // окно ниже по порядку уже закрытый монитор не «перехватывает», а свободный — отмечает
        mark_covered(&mut out, &mons, (-1920, 0, 1920, 1080), "Video");
        assert_eq!(out, [Some("Game".to_string()), Some("Video".to_string())]);
    }

    #[test]
    fn no_monitors_no_answer() {
        let mut out: Vec<Option<String>> = Vec::new();
        mark_covered(&mut out, &[], MON, "Any");
        assert!(out.is_empty());
        // настоящий перебор окон: на каждый монитор — ровно один ответ (и без мониторов — пусто)
        assert!(covered_monitors(&[]).is_empty());
        assert_eq!(covered_monitors(&[(0, MON), (0, LEFT)]).len(), 2);
    }

    // монитор далеко за пределами экрана ни одно настоящее окно закрыть не может
    #[test]
    fn far_monitor_is_free() {
        let far = (-30_000_000, -30_000_000, -29_998_080, -29_998_920);
        assert_eq!(covered_monitors(&[(0, far)]), [None]);
        // эти функции просто спрашивают систему — проверяем, что отвечают без падения
        let _ = (screen_locked(), on_battery());
    }
}
