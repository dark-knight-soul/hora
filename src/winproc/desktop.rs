// Слежка за рабочим столом: Explorer иногда кладёт свой слой обоев поверх наших часов —
// Windows сообщает об этом сама (без опроса), и часы сразу возвращаются на место.
use crate::app::with_app;
use crate::msg::{set_timer, T_ZFIX};
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

// окно рабочего стола и наше главное окно — для обработчика системных событий
pub(crate) static HOST_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
pub(crate) static MAIN_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Windows сообщает: у какого-то окна Explorer поменялся порядок дочерних окон.
/// Если это рабочий стол — сразу проверяем, не закрыл ли слой обоев наши часы.
// SAFETY: функцию вызывает только Windows (подписка в watch_desktop) — в нашем главном потоке, из цикла сообщений.
// Указателей среди параметров нет, сама она опасных действий не делает.
unsafe extern "system" fn on_reorder(_hook: HWINEVENTHOOK, _event: u32, hwnd: HWND, _obj: i32, _child: i32, _thread: u32, _time: u32) {
    if hwnd as isize != HOST_HWND.load(Relaxed) {
        return;
    }
    if with_app(|a| a.clock.fix_z()).is_none() {
        // программа занята — проверим через мгновение
        set_timer(MAIN_HWND.load(Relaxed) as HWND, T_ZFIX, 50);
    }
}

/// Нужна ли новая подписка: `pid` — процесс Explorer, которому принадлежит рабочий стол (0 — узнать
/// не удалось, окно уже закрыто), `hooked` — за каким процессом уже следим (0 — ни за каким).
/// Explorer перезапустился — процесс другой, подписку надо поставить заново.
fn needs_new_hook(pid: u32, hooked: u32) -> bool {
    pid != 0 && pid != hooked
}

/// Подписка на перестановки окон в процессе Explorer (без опроса, система сама сообщает).
pub(crate) fn watch_desktop(host: HWND) {
    static HOOK: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    static HOOK_PID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if host.is_null() {
        return;
    }
    HOST_HWND.store(host as isize, Relaxed);
    let mut pid = 0u32;
    // SAFETY: функция только записывает номер процесса в `pid`; для уже закрытого окна оставит там 0.
    unsafe { GetWindowThreadProcessId(host, &mut pid) };
    if !needs_new_hook(pid, HOOK_PID.load(Relaxed)) {
        return;
    }
    let old = HOOK.load(Relaxed);
    if old != 0 {
        // SAFETY: `old` — подписка, которую мы сами получили от SetWinEventHook и ещё не снимали
        // (после снятия в HOOK сразу записывается новая).
        unsafe { UnhookWinEvent(old as _) };
    }
    // 0x8004 = EVENT_OBJECT_REORDER; 0 = WINEVENT_OUTOFCONTEXT (события приходят в наш цикл сообщений)
    // SAFETY: on_reorder — обычная функция программы, она существует всё время работы; библиотеку
    // с обработчиком не передаём (null), потому что события приходят в наш же процесс.
    let h = unsafe { SetWinEventHook(0x8004, 0x8004, std::ptr::null_mut(), Some(on_reorder), pid, 0, 0) };
    HOOK.store(h as isize, Relaxed);
    HOOK_PID.store(pid, Relaxed);
}

#[cfg(test)]
mod tests {
    use super::needs_new_hook;

    #[test]
    fn hook_follows_explorer_process() {
        // первая подписка
        assert!(needs_new_hook(4321, 0));
        // тот же Explorer — второй раз не подписываемся (иначе события приходили бы дважды)
        assert!(!needs_new_hook(4321, 4321));
        // Explorer перезапустился — у него новый номер процесса
        assert!(needs_new_hook(5000, 4321));
        // окно рабочего стола уже закрыто, процесс узнать не удалось — прежнюю подписку не трогаем
        assert!(!needs_new_hook(0, 4321));
        assert!(!needs_new_hook(0, 0));
    }
}
