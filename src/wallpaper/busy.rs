// Отметка «работа идёт» со сроком давности.
//
// Обычный флаг «занято» снимает тот же поток, что его поставил. Если поток завис (например, на вызове
// к зависшему Explorer), флаг остался бы навсегда — и работа больше не запустилась бы до перезапуска
// программы. Здесь вместо «да/нет» хранится момент начала: отметку старше срока давности считаем
// брошенной, и следующий желающий вправе занять её заново.
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

/// Отметка «работа идёт»: 0 — свободно, иначе момент начала (миллисекунды с запуска Windows).
pub struct BusySince(AtomicU64);

/// Удалось занять отметку.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Claimed {
    /// «Пропуск» владельца: с ним отметку снимают (см. `release`).
    pub token: u64,
    /// Отметку перехватили у зависшей работы: сколько миллисекунд та её держала.
    pub stuck_ms: Option<u64>,
}

impl BusySince {
    pub const fn new() -> Self {
        BusySince(AtomicU64::new(0))
    }

    /// Занять отметку в момент `now`. Удаётся, если она свободна или прежний владелец держит её
    /// дольше `stale_ms`. Проверка и запись — одно неделимое действие, поэтому из двух потоков,
    /// пришедших одновременно, занять удаётся только одному.
    pub fn claim(&self, now: u64, stale_ms: u64) -> Option<Claimed> {
        let token = now.max(1); // 0 занято под «свободно»
        let mut seen = self.0.load(SeqCst);
        loop {
            let stuck_ms = match seen {
                0 => None,
                since if now.saturating_sub(since) > stale_ms => Some(now.saturating_sub(since)),
                _ => return None, // занято, и срок давности ещё не вышел
            };
            match self.0.compare_exchange(seen, token, SeqCst, SeqCst) {
                Ok(_) => return Some(Claimed { token, stuck_ms }),
                Err(other) => seen = other, // кто-то успел раньше — смотрим заново
            }
        }
    }

    /// Снять отметку. Снимает только владелец: если отметку уже перехватили как зависшую,
    /// опоздавший прежний владелец чужую отметку не трогает.
    pub fn release(&self, token: u64) {
        let _ = self.0.compare_exchange(token, 0, SeqCst, SeqCst);
    }

    /// Работа сейчас идёт (и срок давности не вышел)? Нужна только проверкам.
    #[cfg(test)]
    pub fn is_busy(&self, now: u64, stale_ms: u64) -> bool {
        let since = self.0.load(SeqCst);
        since != 0 && now.saturating_sub(since) <= stale_ms
    }
}

/// Миллисекунды с запуска Windows — общие часы для сроков давности (не зависят от перевода часов).
pub fn tick_ms() -> u64 {
    // SAFETY: GetTickCount64 ничего не принимает и только возвращает число.
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_mark_is_claimed_and_released() {
        let b = BusySince::new();
        assert!(!b.is_busy(1_000, 500));
        let c = b.claim(1_000, 500).expect("свободную отметку можно занять");
        assert_eq!(c.stuck_ms, None);
        assert!(b.is_busy(1_200, 500));
        // второй желающий в это время получает отказ
        assert_eq!(b.claim(1_200, 500), None);
        b.release(c.token);
        assert!(!b.is_busy(1_200, 500));
        assert!(b.claim(1_300, 500).is_some());
    }

    // Главное исправление: зависший владелец не держит отметку вечно.
    #[test]
    fn stale_mark_can_be_taken_over() {
        let b = BusySince::new();
        let old = b.claim(1_000, 500).unwrap();
        // срок давности ещё не вышел (граница входит в «занято»)
        assert_eq!(b.claim(1_500, 500), None);
        assert!(b.is_busy(1_500, 500));
        // вышел — отметку можно занять заново, и видно, сколько она провисела
        assert!(!b.is_busy(1_501, 500));
        let new = b.claim(1_501, 500).expect("зависшую отметку можно перехватить");
        assert_eq!(new.stuck_ms, Some(501));
        // прежний владелец «проснулся» и снимает свою отметку — чужую он не трогает
        b.release(old.token);
        assert!(b.is_busy(1_600, 500), "отметку нового владельца снял старый");
        b.release(new.token);
        assert!(!b.is_busy(1_600, 500));
    }

    #[test]
    fn zero_time_still_marks_busy() {
        // сразу после запуска Windows счётчик может быть нулём — отметка всё равно должна встать
        let b = BusySince::new();
        let c = b.claim(0, 500).unwrap();
        assert_eq!(c.token, 1);
        assert_eq!(b.claim(0, 500), None);
        b.release(c.token);
        assert!(b.claim(0, 500).is_some());
    }

    // Из многих потоков, пришедших одновременно, занять отметку удаётся ровно одному
    // (со старой проверкой «прочитал флаг, потом записал» могли пройти двое).
    #[test]
    fn only_one_thread_wins() {
        use std::sync::atomic::AtomicUsize;
        use std::sync::{Arc, Barrier};
        for _ in 0..50 {
            let b = Arc::new(BusySince::new());
            let wins = Arc::new(AtomicUsize::new(0));
            let start = Arc::new(Barrier::new(8));
            let threads: Vec<_> = (0..8)
                .map(|_| {
                    let (b, wins, start) = (b.clone(), wins.clone(), start.clone());
                    std::thread::spawn(move || {
                        start.wait();
                        if b.claim(1_000, 500).is_some() {
                            wins.fetch_add(1, SeqCst);
                        }
                    })
                })
                .collect();
            for t in threads {
                t.join().unwrap();
            }
            assert_eq!(wins.load(SeqCst), 1);
        }
    }

    #[test]
    fn clock_runs_forward() {
        let a = tick_ms();
        let b = tick_ms();
        assert!(b >= a);
    }
}
