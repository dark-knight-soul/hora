// Плавность окна настроек: поток кадров и шаги анимации (прокрутка едет к цели, подсветка
// плавно загорается и гаснет, раздел «въезжает», ручка переключателя переезжает).
use super::access;
use super::input::hit_at;
use super::{State, UI, WM_FRAME};
use windows_sys::Win32::Foundation::{HWND, LRESULT, POINT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// Поток кадров: ждёт обновления экрана (DwmFlush) и шлёт окну WM_FRAME. Живёт, только пока
// что-то движется, — в покое процессор не тратится.
pub(super) static ANIM_RUN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(super) static ANIM_THREAD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(super) static FRAME_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(super) static ANIM_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Плавный выход в конце: быстро начинает, мягко останавливается.
pub(super) fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Всё, что двигалось, сразу встаёт на конечное место: прокрутка — у цели, подсветка горит,
/// раздел «въехал», ручка переключателя переехала.
pub(super) fn finish_now(st: &mut State) {
    st.scroll = st.scroll_target;
    st.hover_t = 1.0;
    st.prev_t = 0.0;
    st.page_t = 1.0;
    st.switch_anim = None;
    st.anim_on = false;
}

/// Запустить кадры анимации (если ещё не идут). Когда в Windows выключены анимации
/// («Параметры → Специальные возможности → Визуальные эффекты → Эффекты анимации»),
/// ничего не едет: следующий кадр сразу показывает конечное состояние.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
pub(super) unsafe fn kick(hwnd: HWND, st: &mut State) {
    use std::sync::atomic::Ordering::SeqCst;
    if !access::get().animate {
        finish_now(st);
        ANIM_RUN.store(false, SeqCst);
        InvalidateRect(hwnd, std::ptr::null(), 0);
        return;
    }
    if !st.anim_on {
        st.anim_on = true;
        st.anim_last = std::time::Instant::now();
        // прошлый кадр мог пропасть вместе с закрытым окном — иначе поток больше не пошлёт ни одного
        FRAME_PENDING.store(false, SeqCst);
    }
    ANIM_HWND.store(hwnd as isize, SeqCst);
    ANIM_RUN.store(true, SeqCst);
    if !ANIM_THREAD.swap(true, SeqCst) {
        let ok = std::thread::Builder::new().stack_size(64 * 1024).spawn(frame_thread).is_ok();
        if !ok {
            // поток не создался — просто сразу показываем конечное состояние, без анимации
            ANIM_THREAD.store(false, SeqCst);
            ANIM_RUN.store(false, SeqCst);
            finish_now(st);
        }
    }
    InvalidateRect(hwnd, std::ptr::null(), 0);
}

/// Период обновления основного монитора (60, 120, 144 Гц — сколько есть).
fn refresh_period() -> std::time::Duration {
    // SAFETY: DEVMODEW — простая структура из чисел (нули корректны), dmSize выставлен;
    // EnumDisplaySettingsW пишет только в неё.
    let hz = unsafe {
        let mut dm: DEVMODEW = std::mem::zeroed();
        dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        if EnumDisplaySettingsW(std::ptr::null(), ENUM_CURRENT_SETTINGS, &mut dm) != 0 {
            dm.dmDisplayFrequency
        } else {
            60
        }
    };
    period_of(hz)
}

/// Длительность кадра при частоте экрана hz.
fn period_of(hz: u32) -> std::time::Duration {
    // 0 и 1 — «по умолчанию у видеокарты»; странные значения тоже заменяем на 60
    let hz = if (30..=360).contains(&hz) { hz } else { 60 };
    std::time::Duration::from_nanos(1_000_000_000 / hz as u64)
}

/// Поток кадров: один кадр на одно обновление монитора.
fn frame_thread() {
    use std::sync::atomic::Ordering::SeqCst;
    use windows_sys::Win32::System::Threading::*;
    // ожидающий таймер высокой точности (Windows 10 1803+); если не создался — обычный sleep
    // SAFETY: таймер без имени и без особых прав; null (не создался) проверяется при каждом ожидании.
    let timer = unsafe {
        CreateWaitableTimerExW(
            std::ptr::null(),
            std::ptr::null(),
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS,
        )
    };
    // SAFETY: timer проверен на null и закрывается только после цикла; due живёт до конца вызова.
    let pause = |d: std::time::Duration| unsafe {
        if timer.is_null() {
            std::thread::sleep(d);
        } else {
            let due: i64 = -((d.as_nanos() / 100) as i64); // минус — «через столько», шаг 100 нс
            if SetWaitableTimer(timer, &due, 0, None, std::ptr::null(), 0) != 0 {
                WaitForSingleObject(timer, 100);
            } else {
                std::thread::sleep(d);
            }
        }
    };
    loop {
        let period = refresh_period();
        let mut next = std::time::Instant::now() + period;
        while ANIM_RUN.load(SeqCst) {
            // главный путь: ждём ближайшего обновления экрана — кадры идут ровно в такт монитору
            let t = std::time::Instant::now();
            // SAFETY: DwmFlush не принимает параметров и просто ждёт обновления экрана.
            let hr = unsafe { windows_sys::Win32::Graphics::Dwm::DwmFlush() };
            if hr == 0 && t.elapsed() >= std::time::Duration::from_millis(2) {
                next = std::time::Instant::now() + period;
            } else {
                // DwmFlush не ждёт (экран заблокирован, удалённый сеанс) — точное расписание с частотой монитора
                let now = std::time::Instant::now();
                if next > now {
                    pause(next - now);
                } else if now - next > period {
                    next = now; // сильно отстали — не догоняем пачкой кадров
                }
                next += period;
            }
            // новый кадр шлём, только когда окно нарисовало прошлый, — очередь не копится
            if !FRAME_PENDING.swap(true, SeqCst) {
                let h = ANIM_HWND.load(SeqCst) as HWND;
                // SAFETY: PostMessageW можно звать из любого потока; для уже закрытого окна он вернёт 0.
                if unsafe { PostMessageW(h, WM_FRAME, 0, 0) } == 0 {
                    FRAME_PENDING.store(false, SeqCst);
                }
            }
        }
        ANIM_THREAD.store(false, SeqCst);
        // пока выходили, анимацию могли запустить снова — тогда продолжаем сами
        if ANIM_RUN.load(SeqCst) && !ANIM_THREAD.swap(true, SeqCst) {
            continue;
        }
        break;
    }
    if !timer.is_null() {
        // SAFETY: таймер создан в начале функции, не null и закрывается один раз.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(timer) };
    }
}

/// Кадр анимации (сообщение WM_FRAME от потока кадров): шаг плавности и немедленная перерисовка.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
pub(super) unsafe fn on_frame(hwnd: HWND) -> LRESULT {
    let now = std::time::Instant::now();
    UI.with(|u| {
        if let Some(st) = u.borrow_mut().as_mut() {
            if st.anim_on {
                // замер ровности: промежутки между кадрами анимации
                if let Some(prev) = st.frame_prev {
                    let gap = (now - prev).as_micros() as u64;
                    st.gaps.frames += 1;
                    st.gaps.total_us += gap;
                    if gap > 25_000 {
                        st.gaps.slow += 1;
                    }
                }
                st.frame_prev = Some(now);
                anim_step(hwnd, st);
                if !st.anim_on {
                    st.frame_prev = None;
                }
            }
        }
    });
    // рисуем сразу, не дожидаясь очереди сообщений (WM_PAINT самый «ленивый»)
    UpdateWindow(hwnd);
    FRAME_PENDING.store(false, std::sync::atomic::Ordering::SeqCst);
    0
}

/// Один шаг анимаций; когда всё доехало — таймер выключается (в покое процессор не тратится).
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура). Указатель на pt — локальная переменная.
unsafe fn anim_step(hwnd: HWND, st: &mut State) {
    let now = std::time::Instant::now();
    let dt = (now - st.anim_last).as_secs_f32().min(0.05) * 1000.0;
    st.anim_last = now;
    // прокрутка: экспоненциально догоняем цель (мягкая остановка)
    let diff = st.scroll_target - st.scroll;
    if diff.abs() < 0.5 {
        st.scroll = st.scroll_target;
    } else {
        st.scroll += diff * (1.0 - (-dt / 75.0).exp());
    }
    st.hover_t = (st.hover_t + dt / 120.0).min(1.0);
    st.prev_t = (st.prev_t - dt / 180.0).max(0.0);
    st.page_t = (st.page_t + dt / 220.0).min(1.0);
    if let Some((id, t, to)) = st.switch_anim {
        let t = t + dt / 170.0;
        st.switch_anim = if t >= 1.0 { None } else { Some((id, t, to)) };
    }
    let done = st.scroll == st.scroll_target && st.hover_t >= 1.0 && st.prev_t <= 0.0 && st.page_t >= 1.0 && st.switch_anim.is_none();
    if done {
        ANIM_RUN.store(false, std::sync::atomic::Ordering::SeqCst);
        st.anim_on = false;
        // прокрутка остановилась — подсветить то, что теперь под курсором (мышь могла не двигаться)
        if st.hover == 0 && !st.dragging && st.pressed == 0 {
            let mut pt = POINT { x: 0, y: 0 };
            if GetCursorPos(&mut pt) != 0 && WindowFromPoint(pt) == hwnd {
                ScreenToClient(hwnd, &mut pt);
                let h = hit_at(st, pt.x, pt.y);
                if h != 0 {
                    set_hover(hwnd, st, h);
                    return;
                }
            }
        }
    }
    InvalidateRect(hwnd, std::ptr::null(), 0);
}

/// Наведение сменилось: прежний элемент плавно гаснет, новый — загорается.
// SAFETY: hwnd — живое окно настроек, вызов идёт из его потока (так зовёт оконная процедура).
pub(super) unsafe fn set_hover(hwnd: HWND, st: &mut State, h: usize) {
    if h == st.hover {
        return;
    }
    st.hover_prev = st.hover;
    st.prev_t = st.hover_t;
    st.hover = h;
    st.hover_t = 0.0;
    kick(hwnd, st);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn ease_out_starts_fast_and_stops_softly() {
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert_eq!(ease_out(0.5), 0.875);
        // за пределами 0..1 — крайние значения
        assert_eq!(ease_out(-2.0), 0.0);
        assert_eq!(ease_out(5.0), 1.0);
        // всё время растёт, первая половина пути проходится быстрее второй
        let mut prev = 0.0;
        for i in 1..=100 {
            let v = ease_out(i as f32 / 100.0);
            assert!(v >= prev && v <= 1.0, "шаг {i}");
            prev = v;
        }
        assert!(ease_out(0.25) - ease_out(0.0) > ease_out(1.0) - ease_out(0.75));
    }

    #[test]
    fn finishing_now_puts_everything_at_its_final_place() {
        // окно посреди всех анимаций сразу: прокрутка едет, подсветка переходит, раздел въезжает
        let mut st = State::new(std::ptr::null_mut(), 1.0, crate::gdip::get().unwrap());
        st.scroll = 10.0;
        st.scroll_target = 240.0;
        (st.hover_t, st.prev_t, st.page_t) = (0.3, 0.6, 0.2);
        st.switch_anim = Some((7, 0.5, true));
        st.anim_on = true;
        finish_now(&mut st);
        assert_eq!(st.scroll, 240.0, "прокрутка сразу у цели");
        assert_eq!((st.hover_t, st.prev_t, st.page_t), (1.0, 0.0, 1.0));
        assert!(st.switch_anim.is_none() && !st.anim_on);
        // сдвиг раздела при «въезде» — ноль: содержимое стоит на своём месте
        assert_eq!(super::super::pages::shift(0.0, st.page_t, 1.0), 0.0);
    }

    #[test]
    fn frame_period_matches_the_screen_rate() {
        assert_eq!(period_of(60), Duration::from_nanos(16_666_666));
        assert_eq!(period_of(144), Duration::from_nanos(6_944_444));
        assert_eq!(period_of(30), Duration::from_nanos(33_333_333));
        assert_eq!(period_of(360), Duration::from_nanos(2_777_777));
        // 0 и 1 — «как решит видеокарта», остальное странное — тоже 60 кадров в секунду
        for hz in [0, 1, 29, 361, 1000, u32::MAX] {
            assert_eq!(period_of(hz), period_of(60), "частота {hz}");
        }
    }
}
