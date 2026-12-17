// Таймеры главного окна (сообщение WM_TIMER): что делать, когда сработал каждый из них.
use super::deferred::Redo;
use super::{flush_deferred, retry_commands, retry_hotkey, retry_menu, REDO, UPD_CHECKED, UPD_READY};
use crate::app::with_app;
use crate::msg::*;
use crate::{live, ui, util};
use windows_sys::Win32::Foundation::HWND;

/// Сработал таймер с номером id.
pub(super) fn on_timer(hwnd: HWND, id: usize) {
    if id == T_RETRY {
        return on_retry(hwnd);
    }
    let done = with_app(|a| match id {
        T_CLOCK => {
            a.clock_timer();
            a.check_schedule();
        }
        T_WALL => a.wall_due(),
        T_UNCOVER => a.uncover(),
        T_RECHANGE => a.rechange(),
        T_ZFIX => {
            kill_timer(hwnd, T_ZFIX);
            a.clock.fix_z();
        }
        T_UPDATE => {
            kill_timer(hwnd, T_UPDATE);
            if a.cfg.update_check {
                a.start_update_check(false);
                set_timer(hwnd, T_UPDATE, 24 * 3600 * 1000); // и дальше раз в сутки
            }
        }
        T_AFTER_WP => a.after_wallpaper(),
        T_WALL_WATCH => a.wall_watch(),
        T_RELOAD => {
            kill_timer(hwnd, T_RELOAD);
            a.reload_if_changed();
        }
        T_BG => {
            kill_timer(hwnd, T_BG);
            a.start_bg();
        }
        T_WEATHER => {
            kill_timer(hwnd, T_WEATHER);
            a.start_weather();
        }
        T_TRIM => {
            kill_timer(hwnd, T_TRIM);
            // При открытом окне настроек память не трогаем: оно тут же подняло бы её обратно
            // (и подтормозило бы). Закрываясь, окно само заводит этот таймер ещё раз.
            if trim_allowed(ui::is_open()) {
                util::trim_memory();
            }
        }
        _ => {}
    });
    if done.is_none() {
        // состояние занято (вложенный вызов) — попробуем чуть позже
        set_timer(hwnd, id, RETRY_MS);
    }
}

/// Возвращать ли память системе прямо сейчас (окно настроек открыто — нет).
fn trim_allowed(settings_open: bool) -> bool {
    !settings_open
}

/// T_RETRY: ещё раз попробовать всё, что не удалось из-за занятого состояния программы.
/// Каждый повтор сам берёт состояние; если оно всё ещё занято, он снова отметит себя (и заведёт
/// таймер). Результаты фоновых потоков повторяются так: окну ещё раз приходит то же сообщение
/// без посылки — сам результат уже лежит в ячейке (или в счётчиках).
fn on_retry(hwnd: HWND) {
    kill_timer(hwnd, T_RETRY);
    for what in REDO.take() {
        match what {
            Redo::Events => flush_deferred(hwnd),
            Redo::Hotkey => retry_hotkey(hwnd),
            Redo::Commands => retry_commands(hwnd),
            Redo::Menu => retry_menu(hwnd),
            Redo::Wallpaper => drop(post(hwnd, WM_WP_DONE, 0, 0)),
            Redo::Weather => drop(post(hwnd, WM_WEATHER_DONE, 0, 0)),
            Redo::Background => drop(post(hwnd, WM_BG_DONE, 0, 0)),
            Redo::Live => drop(post(hwnd, live::WM_LIVE, 0, 0)),
            Redo::MonWalls => drop(post(hwnd, WM_MON_WALLS, 0, 0)),
            Redo::Updates => retry_updates(hwnd),
        }
    }
}

/// Повтор (Redo::Updates): результат проверки или скачивания обновления не удалось обработать — ещё раз.
fn retry_updates(hwnd: HWND) {
    // отметка общая для двух результатов — повторяем только тот, что действительно ждёт
    if UPD_CHECKED.is_waiting() {
        post(hwnd, WM_UPDATE_CHECKED, 0, 0);
    }
    if UPD_READY.is_waiting() {
        post(hwnd, WM_UPDATE_READY, 0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_is_not_trimmed_under_open_settings_window() {
        assert!(trim_allowed(false));
        assert!(!trim_allowed(true));
    }
}
