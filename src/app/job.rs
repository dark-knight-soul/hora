// Учёт подбора обоев: идёт ли он, давно ли, для каких мониторов и что просили, пока он шёл.
//
// Раньше это был один флаг «занято», который снимал только сам фоновый поток. Отсюда три беды:
// завис поток — смена обоев выключена до перезапуска программы; «Следующие обои» во время подбора
// молча пропадали; результат опоздавшего потока нельзя было отличить от результата нового.
// Здесь всё это — простые решения без окон и потоков, поэтому они целиком проверяются тестами.

/// На каких мониторах менять обои.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Scope {
    /// На всех.
    All,
    /// Только на этом (идентификатор монитора для Windows).
    Monitor(Vec<u16>),
}

impl Scope {
    /// Из прежнего вида «только этот монитор или None — все».
    pub(crate) fn from_only(only: Option<Vec<u16>>) -> Scope {
        match only {
            Some(id) => Scope::Monitor(id),
            None => Scope::All,
        }
    }

    /// В прежний вид — для wallpaper::change.
    pub(crate) fn into_only(self) -> Option<Vec<u16>> {
        match self {
            Scope::Monitor(id) => Some(id),
            Scope::All => None,
        }
    }

    /// Подбор для `self` заодно выполнит и просьбу `asked`?
    fn covers(&self, asked: &Scope) -> bool {
        *self == Scope::All || self == asked
    }

    /// Две отложенные просьбы — в одну: разные мониторы — значит, меняем на всех.
    fn merge(self, other: Scope) -> Scope {
        if self == other {
            self
        } else {
            Scope::All
        }
    }
}

/// Идущий подбор.
struct Running {
    ticket: u32, // номер подбора: с ним фоновый поток присылает результат
    since: u64,  // когда начат (миллисекунды, wallpaper::tick_ms)
    scope: Scope,
}

/// Что ответить на просьбу сменить обои.
#[derive(Debug, PartialEq)]
pub(crate) enum Ask {
    /// Запускаем подбор; `ticket` должен вернуться вместе с результатом.
    /// `stuck_ms` — прежний подбор не ответил за срок давности и списан (сколько он длился).
    Start { ticket: u32, stuck_ms: Option<u64> },
    /// Подбор уже идёт и сделает то, что просят, — второй не нужен.
    Covered,
    /// Подбор идёт, но для других мониторов — просьбу запомнили, выполним после него.
    Queued,
}

/// Чей результат пришёл.
#[derive(Debug, PartialEq)]
pub(crate) enum Finish {
    /// Идущего подбора; `next` — что просили, пока он шёл.
    Ours { next: Option<Scope> },
    /// Подбора, который уже списан как зависший (или вовсе не наш): на учёт он не влияет.
    Late,
}

/// Учёт подбора обоев.
pub(crate) struct WallJob {
    running: Option<Running>,
    last_ticket: u32,
    queued: Option<Scope>,
}

impl WallJob {
    pub(crate) const fn new() -> Self {
        WallJob {
            running: None,
            last_ticket: 0,
            queued: None,
        }
    }

    /// Подбор сейчас идёт?
    pub(crate) fn is_busy(&self) -> bool {
        self.running.is_some()
    }

    /// Просьба сменить обои на `scope` в момент `now`; `stale_ms` — срок давности подбора.
    pub(crate) fn ask(&mut self, scope: Scope, now: u64, stale_ms: u64) -> Ask {
        let mut stuck_ms = None;
        if let Some(r) = &self.running {
            let age = now.saturating_sub(r.since);
            if age <= stale_ms {
                if r.scope.covers(&scope) {
                    return Ask::Covered;
                }
                self.queued = Some(match self.queued.take() {
                    Some(q) => q.merge(scope),
                    None => scope,
                });
                return Ask::Queued;
            }
            // Подбор идёт дольше срока давности: поток завис (например, на вызове к Explorer).
            // Не ждём его вечно — начинаем новый. Отложенное при нём уже не нужно: новая просьба свежее.
            stuck_ms = Some(age);
            self.queued = None;
        }
        self.last_ticket = self.last_ticket.wrapping_add(1);
        self.running = Some(Running {
            ticket: self.last_ticket,
            since: now,
            scope,
        });
        Ask::Start {
            ticket: self.last_ticket,
            stuck_ms,
        }
    }

    /// Подбор с этим номером не состоялся (поток не создался) — учёт свободен.
    pub(crate) fn abort(&mut self, ticket: u32) {
        if self.running.as_ref().is_some_and(|r| r.ticket == ticket) {
            self.running = None;
            self.queued = None;
        }
    }

    /// Пришёл результат подбора с номером `ticket`.
    pub(crate) fn finish(&mut self, ticket: u32) -> Finish {
        if self.running.as_ref().is_some_and(|r| r.ticket == ticket) {
            self.running = None;
            Finish::Ours { next: self.queued.take() }
        } else {
            Finish::Late
        }
    }

    /// Сторож: если подбор идёт дольше срока давности — списать его. Возвращает, сколько он длился.
    pub(crate) fn expire(&mut self, now: u64, stale_ms: u64) -> Option<u64> {
        let age = now.saturating_sub(self.running.as_ref()?.since);
        if age <= stale_ms {
            return None;
        }
        self.running = None;
        self.queued = None;
        Some(age)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STALE: u64 = 600_000;

    fn mon(name: &str) -> Scope {
        Scope::Monitor(crate::util::wide(name))
    }

    fn start(job: &mut WallJob, scope: Scope, now: u64) -> u32 {
        match job.ask(scope, now, STALE) {
            Ask::Start { ticket, stuck_ms: None } => ticket,
            other => panic!("ждали запуск подбора, получили {other:?}"),
        }
    }

    #[test]
    fn scope_round_trip() {
        assert_eq!(Scope::from_only(None), Scope::All);
        assert_eq!(Scope::from_only(Some(vec![65, 0])), Scope::Monitor(vec![65, 0]));
        assert_eq!(Scope::All.into_only(), None);
        assert_eq!(Scope::Monitor(vec![65, 0]).into_only(), Some(vec![65, 0]));
    }

    #[test]
    fn first_ask_starts_and_result_frees() {
        let mut job = WallJob::new();
        assert!(!job.is_busy());
        let t = start(&mut job, Scope::All, 1_000);
        assert!(job.is_busy());
        assert_eq!(job.finish(t), Finish::Ours { next: None });
        assert!(!job.is_busy());
        // следующий подбор — с новым номером
        let t2 = start(&mut job, Scope::All, 2_000);
        assert_ne!(t, t2);
    }

    // «Следующие обои» во время подбора на все мониторы: подбор уже идёт — второй не нужен,
    // но и просьба не пропадает молча (вызывающий получает внятный ответ и показывает его).
    #[test]
    fn ask_during_full_change_is_covered() {
        let mut job = WallJob::new();
        let t = start(&mut job, Scope::All, 1_000);
        assert_eq!(job.ask(Scope::All, 1_500, STALE), Ask::Covered);
        assert_eq!(job.ask(mon("A"), 1_600, STALE), Ask::Covered);
        // ничего не отложено: после подбора лишней смены не будет
        assert_eq!(job.finish(t), Finish::Ours { next: None });
    }

    // Подбор идёт только для монитора A, а просят другое — раньше просьба терялась, теперь ждёт.
    #[test]
    fn ask_for_other_monitor_is_queued_and_returned() {
        let mut job = WallJob::new();
        let t = start(&mut job, mon("A"), 1_000);
        assert_eq!(job.ask(mon("A"), 1_100, STALE), Ask::Covered);
        assert_eq!(job.ask(mon("B"), 1_200, STALE), Ask::Queued);
        assert_eq!(job.finish(t), Finish::Ours { next: Some(mon("B")) });
        // очередь отдана один раз
        let t2 = start(&mut job, mon("B"), 2_000);
        assert_eq!(job.finish(t2), Finish::Ours { next: None });
    }

    #[test]
    fn queued_asks_merge() {
        let mut job = WallJob::new();
        let t = start(&mut job, mon("A"), 1_000);
        // один и тот же монитор дважды — остаётся он
        assert_eq!(job.ask(mon("B"), 1_100, STALE), Ask::Queued);
        assert_eq!(job.ask(mon("B"), 1_200, STALE), Ask::Queued);
        assert_eq!(job.finish(t), Finish::Ours { next: Some(mon("B")) });

        // разные мониторы или «все» — меняем на всех
        let t = start(&mut job, mon("A"), 2_000);
        assert_eq!(job.ask(mon("B"), 2_100, STALE), Ask::Queued);
        assert_eq!(job.ask(mon("C"), 2_200, STALE), Ask::Queued);
        assert_eq!(job.finish(t), Finish::Ours { next: Some(Scope::All) });

        let t = start(&mut job, mon("A"), 3_000);
        assert_eq!(job.ask(Scope::All, 3_100, STALE), Ask::Queued);
        assert_eq!(job.ask(mon("B"), 3_200, STALE), Ask::Queued);
        assert_eq!(job.finish(t), Finish::Ours { next: Some(Scope::All) });
    }

    // Главное исправление: зависший подбор не выключает смену обоев навсегда.
    #[test]
    fn stuck_change_is_replaced_after_stale_time() {
        let mut job = WallJob::new();
        let old = start(&mut job, Scope::All, 1_000);
        // срок ещё не вышел — как обычно
        assert_eq!(job.ask(Scope::All, 1_000 + STALE, STALE), Ask::Covered);
        // вышел — новый подбор запускается, и видно, сколько провисел прежний
        let new = match job.ask(Scope::All, 1_001 + STALE, STALE) {
            Ask::Start {
                ticket,
                stuck_ms: Some(ms),
            } => {
                assert_eq!(ms, STALE + 1);
                ticket
            }
            other => panic!("зависший подбор должен был уступить место новому, а вышло {other:?}"),
        };
        assert_ne!(old, new);
        // зависший поток всё-таки ответил: его результат новый подбор не «закрывает»
        assert_eq!(job.finish(old), Finish::Late);
        assert!(job.is_busy(), "опоздавший результат снял отметку нового подбора");
        assert_eq!(job.finish(new), Finish::Ours { next: None });
        assert!(!job.is_busy());
    }

    #[test]
    fn watchdog_expires_only_stale_change() {
        let mut job = WallJob::new();
        assert_eq!(job.expire(5_000, STALE), None, "подбора нет — списывать нечего");
        let t = start(&mut job, mon("A"), 1_000);
        assert_eq!(job.ask(mon("B"), 1_100, STALE), Ask::Queued);
        assert_eq!(job.expire(1_000 + STALE, STALE), None, "срок ещё не вышел");
        assert!(job.is_busy());
        assert_eq!(job.expire(1_001 + STALE, STALE), Some(STALE + 1));
        assert!(!job.is_busy());
        // результат списанного подбора — «опоздавший», отложенное при нём забыто
        assert_eq!(job.finish(t), Finish::Late);
        let t2 = start(&mut job, Scope::All, 2_000 + STALE);
        assert_eq!(job.finish(t2), Finish::Ours { next: None });
    }

    // Поток не создался: учёт свободен сразу, а не «занят навсегда».
    #[test]
    fn abort_frees_the_job() {
        let mut job = WallJob::new();
        let t = start(&mut job, Scope::All, 1_000);
        job.abort(t);
        assert!(!job.is_busy());
        // чужой номер ничего не отменяет
        let t2 = start(&mut job, Scope::All, 2_000);
        job.abort(t);
        assert!(job.is_busy());
        assert_eq!(job.finish(t2), Finish::Ours { next: None });
    }

    #[test]
    fn unknown_result_is_late() {
        let mut job = WallJob::new();
        assert_eq!(job.finish(0), Finish::Late);
        assert_eq!(job.finish(7), Finish::Late);
        let t = start(&mut job, Scope::All, 1_000);
        assert_eq!(job.finish(t.wrapping_add(1)), Finish::Late);
        assert!(job.is_busy());
    }

    // часы пошли назад (такого у счётчика Windows не бывает, но на всякий случай) — не паника и не «завис»
    #[test]
    fn time_going_backwards_is_not_stale() {
        let mut job = WallJob::new();
        start(&mut job, Scope::All, 10_000);
        assert_eq!(job.ask(Scope::All, 5_000, STALE), Ask::Covered);
        assert_eq!(job.expire(0, STALE), None);
    }
}
