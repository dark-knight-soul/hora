// «Ячейка ожидания» для результатов фоновых потоков.
//
// Фоновый поток (погода, смена обоев, обновления) присылает главному окну сообщение с результатом.
// Обработать его сразу можно не всегда: состояние программы бывает занято (сообщение пришло, пока
// выполняется другое действие с тем же состоянием). Поэтому результат сначала кладём в ячейку,
// а окно забирает его, когда состояние свободно; если занято — заводит короткий таймер и пробует ещё раз.
use crate::util;
use std::sync::{Mutex, MutexGuard, PoisonError};

pub(crate) struct Pending<T>(Mutex<Option<T>>);

impl<T> Pending<T> {
    pub(crate) const fn new() -> Self {
        Pending(Mutex::new(None))
    }

    /// Доступ к ячейке. «Отравленный» замок (поток упал, держа его) не мешает: в ячейке лежит
    /// либо целое значение, либо ничего — наполовину записанным оно не бывает.
    fn cell(&self) -> MutexGuard<'_, Option<T>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Положить результат (прежний, если его так и не забрали, заменяется).
    pub(crate) fn put(&self, value: T) {
        *self.cell() = Some(value);
    }

    /// Забрать результат. Замок отпускается сразу — обработчик результата работает уже без него
    /// (иначе новое сообщение, пришедшее во время обработки, подвесило бы поток на этом же замке).
    pub(crate) fn take(&self) -> Option<T> {
        self.cell().take()
    }

    /// В ячейке лежит необработанный результат?
    pub(crate) fn is_waiting(&self) -> bool {
        self.cell().is_some()
    }

    /// Принять сообщение окна с посылкой типа P в lParam (см. util::parcel_new) и положить её в ячейку.
    /// Возвращает false, если сообщение не наше — тогда его надо просто пропустить.
    pub(crate) fn accept<P: 'static>(&self, lp: isize, wrap: impl FnOnce(P) -> T) -> bool {
        match util::parcel_take::<P>(lp) {
            Some(p) => self.put(wrap(p)),
            None if lp != 0 => return false, // не наша посылка (поддельное сообщение)
            None => {}                       // повтор по таймеру: результат уже лежит в ячейке
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::Pending;
    use crate::util;

    #[test]
    fn put_then_take_once() {
        let cell: Pending<u32> = Pending::new();
        assert!(!cell.is_waiting());
        assert_eq!(cell.take(), None);
        cell.put(7);
        assert!(cell.is_waiting());
        assert_eq!(cell.take(), Some(7));
        // второй раз забирать нечего
        assert!(!cell.is_waiting());
        assert_eq!(cell.take(), None);
    }

    // новый результат заменяет тот, что не успели забрать
    #[test]
    fn newer_value_replaces_older() {
        let cell: Pending<&str> = Pending::new();
        cell.put("старый");
        cell.put("новый");
        assert_eq!(cell.take(), Some("новый"));
    }

    // настоящая посылка попадает в ячейку (через wrap — к ней можно что-то добавить)
    #[test]
    fn accept_takes_our_parcel() {
        let cell: Pending<(bool, String)> = Pending::new();
        let lp = util::parcel_new(String::from("готово"));
        assert!(cell.accept(lp, |s: String| (true, s)));
        assert_eq!(cell.take(), Some((true, String::from("готово"))));
        // посылку забрали — тот же номер второй раз уже «не наш»
        assert!(!cell.accept(lp, |s: String| (true, s)));
        assert!(!cell.is_waiting());
    }

    // lParam = 0 — это повтор по таймеру: ячейку не трогаем
    #[test]
    fn accept_zero_keeps_waiting_value() {
        let cell: Pending<u32> = Pending::new();
        cell.put(3);
        assert!(cell.accept(0, |v: u32| v));
        assert_eq!(cell.take(), Some(3));
        // и с пустой ячейкой повтор — не ошибка
        assert!(cell.accept(0, |v: u32| v));
        assert_eq!(cell.take(), None);
    }

    // чужое число или посылка другого типа — сообщение пропускаем, ячейка остаётся как была
    #[test]
    fn accept_rejects_foreign_messages() {
        let cell: Pending<u32> = Pending::new();
        cell.put(1);
        assert!(!cell.accept(0x1234, |v: u32| v));
        let other = util::parcel_new(String::from("другой тип"));
        assert!(!cell.accept(other, |v: u32| v));
        assert_eq!(cell.take(), Some(1));
        // посылка другого типа осталась целой — её может забрать тот, кому она предназначалась
        assert_eq!(util::parcel_take::<String>(other), Some(String::from("другой тип")));
    }
}
