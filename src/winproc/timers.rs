// Таймеры главного окна (сообщение WM_TIMER): что делать, когда сработал каждый из них.
use super::{flush_deferred, retry_commands, retry_hotkey, retry_menu, UPD_CHECKED, UPD_READY};
use crate::app::with_app;
use crate::msg::*;
use crate::{live, ui, util};
use windows_sys::Win32::Foundation::HWND;

/// Сработал таймер с номером id.
pub(super) fn on_timer(hwnd: HWND, id: usize) {
    // эти повторы сами берут состояние программы (и сами назначают следующий повтор, если оно занято)
    match id {
        T_SYS_RETRY => return flush_deferred(hwnd),
        T_HOTKEY_RETRY => return retry_hotkey(hwnd),
        T_CMD_RETRY => return retry_commands(hwnd),
        T_MENU_RETRY => return retry_menu(hwnd),
        _ => {}
    }
    let done = with_app(|a| match id {
        T_CLOCK => {
            a.clock_timer();
            a.check_schedule();
        }
        T_WALL => a.wall_due(),
        T_WP_RETRY => post_again(hwnd, id, WM_WP_DONE),
        T_UNCOVER => a.uncover(),
        T_RECHANGE => a.rechange(),
        T_UPD_RETRY => retry_updates(hwnd),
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
        T_LIVE_RETRY => post_again(hwnd, id, live::WM_LIVE),
        T_AFTER_WP => a.after_wallpaper(),
        T_MON_RETRY => post_again(hwnd, id, WM_MON_WALLS),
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
        T_WEATHER_RETRY => post_again(hwnd, id, WM_WEATHER_DONE),
        T_BG_RETRY => post_again(hwnd, id, WM_BG_DONE),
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

/// Таймер-повтор: остановить его и ещё раз прислать окну сообщение, которое не удалось обработать
/// (без посылки — результат уже лежит в ячейке или в счётчиках).
fn post_again(hwnd: HWND, timer: usize, msg: u32) {
    kill_timer(hwnd, timer);
    post(hwnd, msg, 0, 0);
}

/// T_UPD_RETRY: результат проверки или скачивания обновления не удалось обработать — ещё раз.
fn retry_updates(hwnd: HWND) {
    kill_timer(hwnd, T_UPD_RETRY);
    // таймер общий для двух результатов — повторяем только тот, что действительно ждёт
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
