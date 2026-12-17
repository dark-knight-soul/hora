// Номера сообщений главного окна и его таймеров, а ещё короткие безопасные обёртки над таймерами
// и отправкой сообщений — чтобы в остальном коде не повторять один и тот же unsafe.
use crate::util;
use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, PostMessageW, SetTimer, WM_APP};

// ---- сообщения главного окна ----
pub(crate) const WM_TRAY: u32 = WM_APP + 1; // щелчки по значку в трее
pub(crate) const WM_WP_DONE: u32 = WM_APP + 2; // обои подобраны и поставлены (или ошибка)
pub(crate) const WM_BG_DONE: u32 = WM_APP + 3; // фон под часами готов
pub(crate) const WM_OPEN_UI: u32 = WM_APP + 4; // открыть окно настроек (в том числе по просьбе второй копии программы)
pub(crate) const WM_WEATHER_DONE: u32 = WM_APP + 5; // погода загружена (или ошибка)
pub(crate) const WM_UPDATE_CHECKED: u32 = WM_APP + 6; // проверка обновлений закончилась
pub(crate) const WM_UPDATE_READY: u32 = WM_APP + 7; // обновление скачано и проверено (или ошибка)
pub(crate) const WM_MON_WALLS: u32 = WM_APP + 8; // фоновый поток узнал у Windows, какие обои на каком мониторе

// ---- таймеры главного окна ----
pub(crate) const T_CLOCK: usize = 1; // следующая перерисовка часов
pub(crate) const T_WALL: usize = 2; // пора менять обои
pub(crate) const T_RELOAD: usize = 3; // config.ini изменился — перечитать
pub(crate) const T_TRIM: usize = 4; // вернуть системе лишнюю память
pub(crate) const T_BG: usize = 5; // собрать фон под часами
pub(crate) const T_BG_RETRY: usize = 6; // готовый фон не приняли (состояние было занято) — ещё раз
pub(crate) const T_WEATHER: usize = 7; // пора обновить погоду
pub(crate) const T_WEATHER_RETRY: usize = 8; // загруженная погода ждёт свободного состояния
pub(crate) const T_WP_RETRY: usize = 9; // результат смены обоев ждёт свободного состояния
pub(crate) const T_SYS_RETRY: usize = 10; // системное событие пришло, когда программа была занята
pub(crate) const T_ZFIX: usize = 11; // вернуть часы под иконки, если Explorer положил поверх свой слой
pub(crate) const T_AFTER_WP: usize = 12; // повторная проверка часов после смены обоев
pub(crate) const T_LIVE_RETRY: usize = 13; // новости живых обоев не разобраны (состояние было занято) — ещё раз
pub(crate) const T_UPDATE: usize = 14; // проверка обновлений (через полминуты после запуска, потом раз в сутки)
pub(crate) const T_UPD_RETRY: usize = 15; // результат проверки/скачивания обновления ждёт свободного состояния
pub(crate) const T_RECHANGE: usize = 16; // категории меняют щелчками подряд — подбираем, когда щёлкать перестали
pub(crate) const T_UNCOVER: usize = 17; // обои сменились за закрытым столом — ждём, когда его снова будет видно
pub(crate) const T_MON_RETRY: usize = 18; // снимок «какие обои на каком мониторе» ждёт свободного состояния
pub(crate) const T_HOTKEY_RETRY: usize = 19; // горячую клавишу нажали, когда программа была занята, — выполнить чуть позже
pub(crate) const T_WALL_WATCH: usize = 20; // сторож подбора обоев: не ответил за срок давности — считаем зависшим
pub(crate) const T_CMD_RETRY: usize = 21; // команду меню выбрали, когда программа была занята, — выполнить чуть позже
pub(crate) const T_MENU_RETRY: usize = 22; // меню значка просили открыть, когда программа была занята, — открыть чуть позже

/// Через сколько миллисекунд повторять то, что не удалось сделать из-за занятого состояния программы.
/// Состояние бывает занято доли секунды (пока выполняется другое действие с ним), поэтому повтор скорый.
pub(crate) const RETRY_MS: u32 = 200;

/// Завести таймер окна (или перезавести уже идущий с тем же номером).
pub(crate) fn set_timer(hwnd: HWND, id: usize, ms: u32) {
    // SAFETY: SetTimer не читает память по описателю окна — для закрытого или чужого окна
    // он просто вернёт ошибку; своей функции-обработчика мы не передаём (None).
    unsafe { SetTimer(hwnd, id, ms, None) };
}

/// Остановить таймер окна (если такого нет — ничего не случится).
pub(crate) fn kill_timer(hwnd: HWND, id: usize) {
    // SAFETY: KillTimer только ищет таймер по описателю окна и номеру; неверные значения дают ошибку, а не порчу памяти.
    unsafe { KillTimer(hwnd, id) };
}

/// Положить сообщение в очередь окна. false — не получилось (окно уже закрыто).
pub(crate) fn post(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
    // SAFETY: PostMessageW сам ничего не разыменовывает; числа wp/lp разбирает получатель —
    // наше окно принимает lp только как посылку, которую выдал util::parcel_new (см. Pending::accept).
    unsafe { PostMessageW(hwnd, msg, wp, lp) != 0 }
}

/// Отправить окну результат фонового потока. Значение едет «посылкой» (см. util::parcel_new);
/// если окна уже нет — забираем посылку обратно, иначе она осталась бы в памяти навсегда.
/// hwnd — числом, потому что описатель окна нельзя передать в другой поток как есть.
pub(crate) fn post_parcel<T: Send + 'static>(hwnd: usize, msg: u32, wp: WPARAM, value: T) {
    let parcel = util::parcel_new(value);
    if !post(hwnd as HWND, msg, wp, parcel) {
        drop(util::parcel_take::<T>(parcel));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Два таймера с одним номером тихо подменяли бы друг друга (SetTimer перезаводит таймер с тем же
    // номером), а два одинаковых сообщения попадали бы не в тот обработчик.
    #[test]
    fn timer_and_message_numbers_are_unique() {
        let timers = [
            T_CLOCK,
            T_WALL,
            T_RELOAD,
            T_TRIM,
            T_BG,
            T_BG_RETRY,
            T_WEATHER,
            T_WEATHER_RETRY,
            T_WP_RETRY,
            T_SYS_RETRY,
            T_ZFIX,
            T_AFTER_WP,
            T_LIVE_RETRY,
            T_UPDATE,
            T_UPD_RETRY,
            T_RECHANGE,
            T_UNCOVER,
            T_MON_RETRY,
            T_HOTKEY_RETRY,
            T_WALL_WATCH,
            T_CMD_RETRY,
            T_MENU_RETRY,
        ];
        let mut seen = timers.to_vec();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), timers.len(), "номера таймеров повторяются");
        assert!(!timers.contains(&0), "номер 0 у таймера окна не используем");

        let messages = [
            WM_TRAY,
            WM_WP_DONE,
            WM_BG_DONE,
            WM_OPEN_UI,
            WM_WEATHER_DONE,
            WM_UPDATE_CHECKED,
            WM_UPDATE_READY,
            WM_MON_WALLS,
        ];
        let mut seen = messages.to_vec();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), messages.len(), "номера сообщений повторяются");
        // свои сообщения — только в отведённом для программ диапазоне WM_APP..0xBFFF
        assert!(messages.iter().all(|m| (WM_APP + 1..=0xBFFF).contains(m)));
    }

    // Окна с таким описателем нет — отправка не удаётся, и посылка не остаётся в памяти навсегда:
    // её забирают обратно и уничтожают.
    #[test]
    fn parcel_to_missing_window_is_taken_back() {
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        use std::sync::Arc;
        /// Значение, которое сообщает о своём уничтожении.
        struct Mark(Arc<AtomicBool>);
        impl Drop for Mark {
            fn drop(&mut self) {
                self.0.store(true, SeqCst);
            }
        }
        let dropped = Arc::new(AtomicBool::new(false));
        // 1 — заведомо не описатель окна (настоящие Windows выдаёт совсем другими числами)
        post_parcel(1, WM_WP_DONE, 0, Mark(dropped.clone()));
        assert!(dropped.load(SeqCst), "посылка для несуществующего окна осталась в памяти");
    }
}
