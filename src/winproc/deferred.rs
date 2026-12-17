// События, которые нельзя терять, даже если состояние программы в этот миг занято.
//
// Состояние (App) бывает занято, когда сообщение приходит посреди другого действия с ним (Windows
// доставляет некоторые сообщения «вне очереди»). Раньше такие события — перевод часов, пробуждение
// компьютера, перезапуск Explorer, закрытие программы — молча пропадали: часы оставались со старым
// временем, значок не возвращался в трей или, наоборот, оставался там после выхода.
// Теперь событие сначала запоминается, а выполняется, когда состояние свободно (сразу или по таймеру).
// Здесь — только учёт и решения, без окон: это проверяется тестами.
use crate::menu::Command;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::SeqCst};
use std::sync::Mutex;

/// Перерисовать часы (перевели время, поменялась рабочая область).
pub(super) const CLOCK: u32 = 1;
/// Поменялись обои или экраны: фон под часами и снимок «какие обои где» — заново.
pub(super) const BG: u32 = 1 << 1;
/// Компьютер проснулся: часы, таймер смены обоев и погода — заново.
pub(super) const RESUME: u32 = 1 << 2;
/// Explorer перезапустился: вернуть значок в трей и пересоздать окна часов.
pub(super) const TASKBAR: u32 = 1 << 3;

/// Одно действие с состоянием программы.
#[derive(Debug, PartialEq, Clone, Copy)]
pub(super) enum Step {
    TrayAdd,
    ClockDestroy,
    RequestBg,
    RefreshMonWalls,
    TickClock,
    ScheduleWallpaper,
    StartWeather,
    TrimLater,
}

/// Что сделать по набору событий. Несколько событий, накопившихся за время ожидания, выполняются
/// одним заходом: каждое действие — один раз и в верном порядке (сначала убрать старые окна часов,
/// потом рисовать новые; таймер обоев — после перерисовки).
pub(super) fn steps(events: u32) -> Vec<Step> {
    let has = |e: u32| events & e != 0;
    let mut v = Vec::new();
    if has(TASKBAR) {
        v.extend([Step::TrayAdd, Step::ClockDestroy]);
    }
    if has(BG) {
        v.extend([Step::RequestBg, Step::RefreshMonWalls]);
    }
    if has(CLOCK | BG | RESUME | TASKBAR) {
        v.push(Step::TickClock);
    }
    if has(RESUME) {
        v.extend([Step::ScheduleWallpaper, Step::StartWeather]);
    }
    if has(TASKBAR) {
        // окна часов созданы заново — лишнюю память вернём системе чуть позже
        v.push(Step::TrimLater);
    }
    v
}

/// Накопленные события (биты CLOCK, BG, …), ждущие свободного состояния.
pub(super) struct Deferred(AtomicU32);

impl Deferred {
    pub(super) const fn new() -> Self {
        Deferred(AtomicU32::new(0))
    }

    /// Запомнить события.
    pub(super) fn add(&self, events: u32) {
        self.0.fetch_or(events, SeqCst);
    }

    /// Попробовать выполнить всё накопленное. `run` получает набор событий и отвечает, удалось ли
    /// (false — состояние занято). Возвращает true, если что-то осталось и нужен повтор по таймеру.
    /// События забираются до вызова `run`: если во время него придёт новое, оно не сотрётся,
    /// а дождётся следующего захода.
    pub(super) fn flush(&self, run: impl FnOnce(u32) -> bool) -> bool {
        let todo = self.0.swap(0, SeqCst);
        if todo != 0 && !run(todo) {
            self.0.fetch_or(todo, SeqCst);
        }
        self.0.load(SeqCst) != 0
    }
}

/// Что ждёт повтора по общему таймеру T_RETRY. Раньше у каждого вида был свой таймер повтора
/// (десять штук) и своя ветка в обработчике таймеров; теперь таймер один, а здесь — отметки,
/// что именно повторить.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Redo {
    /// Системные события (Deferred).
    Events,
    /// Горячая клавиша (WaitingPress).
    Hotkey,
    /// Команды меню (WaitingCommands).
    Commands,
    /// Щелчок по значку в трее — открыть меню.
    Menu,
    /// Результат смены обоев.
    Wallpaper,
    /// Загруженная погода.
    Weather,
    /// Готовый фон под часами.
    Background,
    /// Новости живых обоев.
    Live,
    /// Снимок «какие обои на каком мониторе».
    MonWalls,
    /// Результат проверки или скачивания обновления.
    Updates,
}

impl Redo {
    /// Все виды — в том порядке, в каком их повторяем.
    const ALL: [Redo; 10] = [
        Redo::Events,
        Redo::Hotkey,
        Redo::Commands,
        Redo::Menu,
        Redo::Wallpaper,
        Redo::Weather,
        Redo::Background,
        Redo::Live,
        Redo::MonWalls,
        Redo::Updates,
    ];

    fn bit(self) -> u32 {
        1 << self as u32
    }
}

/// Отметки «что ждёт повтора».
pub(super) struct Redos(AtomicU32);

impl Redos {
    pub(super) const fn new() -> Self {
        Redos(AtomicU32::new(0))
    }

    /// Отметить. true — до этого ничего не ждало: общий таймер надо завести (если что-то уже
    /// ждало, таймер уже идёт — перезаводить его незачем, иначе ждавшее откладывалось бы снова).
    pub(super) fn add(&self, r: Redo) -> bool {
        self.0.fetch_or(r.bit(), SeqCst) == 0
    }

    /// Снять отметку (это уже сделано другим путём).
    pub(super) fn forget(&self, r: Redo) {
        self.0.fetch_and(!r.bit(), SeqCst);
    }

    /// Забрать все отметки — в постоянном порядке Redo::ALL. Что во время повтора снова окажется
    /// занятым, отметится заново.
    pub(super) fn take(&self) -> Vec<Redo> {
        let bits = self.0.swap(0, SeqCst);
        Redo::ALL.into_iter().filter(|r| bits & r.bit() != 0).collect()
    }
}

/// Уборка при выходе, которую не удалось сделать сразу (состояние было занято в момент закрытия окна).
pub(super) struct Leftover(AtomicBool);

impl Leftover {
    pub(super) const fn new() -> Self {
        Leftover(AtomicBool::new(false))
    }

    /// Окно закрывается: пробуем убраться сразу; не вышло — запоминаем, что уборка за нами.
    pub(super) fn run_or_keep(&self, try_now: impl FnOnce() -> bool) {
        if !try_now() {
            self.0.store(true, SeqCst);
        }
    }

    /// Цикл сообщений закончился (вложенные вызовы вернулись, состояние свободно): доделать уборку,
    /// если она осталась. Возвращает false, только если она была нужна и снова не удалась.
    pub(super) fn finish(&self, try_now: impl FnOnce() -> bool) -> bool {
        !self.0.swap(false, SeqCst) || try_now()
    }
}

/// Сколько раз пробуем выполнить нажатие (горячую клавишу, команду меню, щелчок по значку), если
/// состояние занято (раз в 200 мс — две секунды).
/// Дольше не ждём: «Следующие обои», сработавшие через минуту после нажатия, только удивят.
pub(super) const PRESS_TRIES: u32 = 10;

/// Одно нажатие, сделанное, когда состояние было занято: его номер и сколько попыток уже сделано.
/// Так ждут горячая клавиша (номер — её собственный) и щелчок по значку в трее (номер условный).
pub(super) struct WaitingPress {
    id: AtomicI32, // 0 — никто не ждёт
    tries: AtomicU32,
}

impl WaitingPress {
    pub(super) const fn new() -> Self {
        WaitingPress {
            id: AtomicI32::new(0),
            tries: AtomicU32::new(0),
        }
    }

    /// Нажатие с номером `id` не удалось выполнить с попытки номер `attempt` (первая — 0).
    /// true — запомнили, нужен повтор по таймеру; false — попытки кончились, нажатие отброшено.
    pub(super) fn keep(&self, id: i32, attempt: u32) -> bool {
        if attempt + 1 >= PRESS_TRIES {
            self.id.store(0, SeqCst);
            return false;
        }
        self.id.store(id, SeqCst);
        self.tries.store(attempt + 1, SeqCst);
        true
    }

    /// Забрать ждущее нажатие: (номер, какая это будет попытка).
    pub(super) fn take(&self) -> Option<(i32, u32)> {
        match self.id.swap(0, SeqCst) {
            0 => None,
            id => Some((id, self.tries.load(SeqCst))),
        }
    }
}

/// Что стало с очередью команд после очередного захода.
#[derive(Debug, PartialEq)]
pub(super) enum Flush {
    /// Очередь пуста: всё выполнено (или ждать было нечего).
    Done,
    /// Состояние всё ещё занято — нужен повтор по таймеру.
    Again,
    /// Состояние занято слишком долго — столько команд отброшено.
    GaveUp(usize),
}

/// Команды меню (из трея и из окна настроек), выбранные, когда состояние было занято.
/// Раньше такая команда просто пропадала: пункт меню или кнопка будто «не нажались».
/// В отличие от горячей клавиши здесь очередь: в окне настроек успевают нажать два переключателя
/// подряд, и выполнить их надо оба и в том же порядке.
pub(super) struct WaitingCommands {
    queue: Mutex<VecDeque<Command>>,
    tries: AtomicU32, // сколько заходов подряд первая в очереди команда не выполнилась
}

impl WaitingCommands {
    pub(super) const fn new() -> Self {
        WaitingCommands {
            queue: Mutex::new(VecDeque::new()),
            tries: AtomicU32::new(0),
        }
    }

    /// Очередь. Замок берём на одно действие и сразу отпускаем: во время выполнения команды может
    /// прийти следующая (вложенное сообщение) — она должна суметь встать в очередь.
    fn queue(&self) -> std::sync::MutexGuard<'_, VecDeque<Command>> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Никто не ждёт?
    pub(super) fn is_empty(&self) -> bool {
        self.queue().is_empty()
    }

    /// Поставить команду в конец очереди.
    pub(super) fn push(&self, cmd: Command) {
        self.queue().push_back(cmd);
    }

    /// Забыть всё, что ждёт (программа закрывается).
    pub(super) fn clear(&self) {
        self.queue().clear();
        self.tries.store(0, SeqCst);
    }

    /// Выполнить ждущие команды по порядку. `run` отвечает, удалось ли (false — состояние занято;
    /// тогда команда остаётся первой в очереди, а остальные ждут за ней).
    pub(super) fn flush(&self, mut run: impl FnMut(Command) -> bool) -> Flush {
        loop {
            let next = self.queue().pop_front();
            let Some(cmd) = next else {
                self.tries.store(0, SeqCst);
                return Flush::Done;
            };
            if run(cmd) {
                self.tries.store(0, SeqCst);
                continue;
            }
            if self.tries.fetch_add(1, SeqCst) + 1 >= PRESS_TRIES {
                let mut q = self.queue();
                let dropped = q.len() + 1;
                q.clear();
                self.tries.store(0, SeqCst);
                return Flush::GaveUp(dropped);
            }
            self.queue().push_front(cmd);
            return Flush::Again;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_for_single_events() {
        // перевели часы или поменялась рабочая область — только перерисовать часы
        assert_eq!(steps(CLOCK), [Step::TickClock]);
        // поменялись обои или экраны
        assert_eq!(steps(BG), [Step::RequestBg, Step::RefreshMonWalls, Step::TickClock]);
        // компьютер проснулся
        assert_eq!(steps(RESUME), [Step::TickClock, Step::ScheduleWallpaper, Step::StartWeather]);
        // Explorer перезапустился: значок, затем старые окна часов прочь и новые
        assert_eq!(
            steps(TASKBAR),
            [Step::TrayAdd, Step::ClockDestroy, Step::TickClock, Step::TrimLater]
        );
        assert_eq!(steps(0), []);
    }

    #[test]
    fn several_events_run_each_step_once_in_order() {
        let all = steps(CLOCK | BG | RESUME | TASKBAR);
        assert_eq!(
            all,
            [
                Step::TrayAdd,
                Step::ClockDestroy,
                Step::RequestBg,
                Step::RefreshMonWalls,
                Step::TickClock,
                Step::ScheduleWallpaper,
                Step::StartWeather,
                Step::TrimLater,
            ]
        );
        // старые окна часов убираются раньше, чем рисуются новые
        let pos = |s: Step| all.iter().position(|x| *x == s).unwrap();
        assert!(pos(Step::ClockDestroy) < pos(Step::TickClock));
        // часы перерисовываются один раз, сколько бы событий ни накопилось
        assert_eq!(steps(CLOCK | BG | RESUME).iter().filter(|s| **s == Step::TickClock).count(), 1);
    }

    // Главное исправление: событие, пришедшее при занятом состоянии, не пропадает.
    #[test]
    fn event_survives_busy_state() {
        let d = Deferred::new();
        d.add(RESUME);
        // состояние занято — событие остаётся, нужен повтор
        assert!(d.flush(|_| false));
        assert!(d.flush(|_| false));
        // освободилось — выполняется ровно то, что ждало, и больше повторять нечего
        let mut seen = 0;
        assert!(!d.flush(|todo| {
            seen = todo;
            true
        }));
        assert_eq!(seen, RESUME);
        // второй раз то же событие не выполняется
        assert!(!d.flush(|_| panic!("выполнять уже нечего")));
    }

    #[test]
    fn events_pile_up_while_busy() {
        let d = Deferred::new();
        d.add(CLOCK);
        assert!(d.flush(|_| false));
        d.add(TASKBAR);
        d.add(CLOCK);
        let mut seen = 0;
        assert!(!d.flush(|todo| {
            seen = todo;
            true
        }));
        assert_eq!(seen, CLOCK | TASKBAR);
    }

    // Пока выполняются накопленные события, пришло новое (вложенное сообщение) — оно не стирается.
    #[test]
    fn event_added_during_run_is_kept() {
        let d = Deferred::new();
        d.add(BG);
        let again = d.flush(|todo| {
            assert_eq!(todo, BG);
            d.add(BG); // тот же вид события пришёл ещё раз, пока шла обработка
            d.add(RESUME);
            true
        });
        assert!(again, "новые события ждут следующего захода");
        let mut seen = 0;
        assert!(!d.flush(|todo| {
            seen = todo;
            true
        }));
        assert_eq!(seen, BG | RESUME);
    }

    // Закрытие при занятом состоянии: уборка (остановить живые обои, убрать окна часов) не теряется,
    // а выполняется после цикла сообщений — один раз.
    #[test]
    fn shutdown_cleanup_is_finished_later() {
        let l = Leftover::new();
        l.run_or_keep(|| false);
        let mut runs = 0;
        assert!(l.finish(|| {
            runs += 1;
            true
        }));
        assert_eq!(runs, 1);
        assert!(l.finish(|| panic!("уборка уже сделана")));
    }

    #[test]
    fn shutdown_cleanup_done_at_once_is_not_repeated() {
        let l = Leftover::new();
        l.run_or_keep(|| true);
        assert!(l.finish(|| panic!("уборка уже сделана при закрытии окна")));
        // и без закрытия окна доделывать нечего
        assert!(Leftover::new().finish(|| panic!("окно не закрывали")));
        // уборка была нужна и снова не удалась — об этом надо знать (пишется в журнал)
        let l = Leftover::new();
        l.run_or_keep(|| false);
        assert!(!l.finish(|| false));
    }

    #[test]
    fn hotkey_waits_for_free_state() {
        let w = WaitingPress::new();
        assert_eq!(w.take(), None);
        assert!(w.keep(3, 0));
        assert_eq!(w.take(), Some((3, 1)));
        // забрали — второй раз клавиша не срабатывает
        assert_eq!(w.take(), None);
        // новая клавиша заменяет ждущую: выполняется последнее, что нажали
        assert!(w.keep(1, 0));
        assert!(w.keep(4, 0));
        assert_eq!(w.take(), Some((4, 1)));
    }

    #[test]
    fn hotkey_is_dropped_after_too_many_tries() {
        let w = WaitingPress::new();
        let mut attempt = 0;
        let mut kept = 0;
        while w.keep(2, attempt) {
            kept += 1;
            let (id, next) = w.take().unwrap();
            assert_eq!(id, 2);
            attempt = next;
            assert!(kept < 100, "повторы не кончаются");
        }
        // всего попыток — PRESS_TRIES (первая и повторы), после последней клавиша отброшена
        assert_eq!(attempt + 1, PRESS_TRIES);
        assert_eq!(w.take(), None);
    }

    // Главное исправление: команда меню, выбранная при занятом состоянии, не пропадает.
    #[test]
    fn command_survives_busy_state() {
        let w = WaitingCommands::new();
        assert!(w.is_empty());
        assert_eq!(w.flush(|_| panic!("ждать некому")), Flush::Done);
        w.push(Command::Next);
        assert!(!w.is_empty());
        // состояние занято — команда остаётся, нужен повтор
        assert_eq!(w.flush(|_| false), Flush::Again);
        assert_eq!(w.flush(|_| false), Flush::Again);
        // освободилось — выполняется ровно она, и один раз
        let mut seen = Vec::new();
        assert_eq!(
            w.flush(|c| {
                seen.push(c);
                true
            }),
            Flush::Done
        );
        assert_eq!(seen, [Command::Next]);
        assert!(w.is_empty());
        assert_eq!(w.flush(|_| panic!("выполнять уже нечего")), Flush::Done);
    }

    // Несколько нажатий подряд выполняются все и в том же порядке; пока первая не прошла, остальные ждут.
    #[test]
    fn commands_keep_their_order() {
        let w = WaitingCommands::new();
        for c in [Command::Seconds, Command::Pause, Command::Interval(2)] {
            w.push(c);
        }
        let mut asked = Vec::new();
        assert_eq!(
            w.flush(|c| {
                asked.push(c);
                false
            }),
            Flush::Again
        );
        assert_eq!(
            asked,
            [Command::Seconds],
            "до второй команды очередь не доходит, пока первая не выполнена"
        );
        // первая прошла, на второй состояние снова занято
        let mut done = Vec::new();
        assert_eq!(
            w.flush(|c| {
                if c == Command::Pause {
                    return false;
                }
                done.push(c);
                true
            }),
            Flush::Again
        );
        assert_eq!(done, [Command::Seconds]);
        assert_eq!(
            w.flush(|c| {
                done.push(c);
                true
            }),
            Flush::Done
        );
        assert_eq!(done, [Command::Seconds, Command::Pause, Command::Interval(2)]);
    }

    // Пока команда выполняется, нажали ещё одну (вложенное сообщение) — она встаёт в очередь и
    // выполняется тем же заходом, после текущей.
    #[test]
    fn command_added_during_run_is_kept() {
        let w = WaitingCommands::new();
        w.push(Command::Pause);
        let mut done = Vec::new();
        let result = w.flush(|c| {
            if c == Command::Pause {
                w.push(Command::Next);
            }
            done.push(c);
            true
        });
        assert_eq!(result, Flush::Done);
        assert_eq!(done, [Command::Pause, Command::Next]);
    }

    // Состояние занято дольше двух секунд — команды отбрасываются (и это видно в журнале), а не
    // срабатывают через минуту, когда их уже не ждут.
    #[test]
    fn commands_are_dropped_after_too_many_tries() {
        let w = WaitingCommands::new();
        w.push(Command::Next);
        w.push(Command::Pause);
        for _ in 1..PRESS_TRIES {
            assert_eq!(w.flush(|_| false), Flush::Again);
        }
        assert_eq!(w.flush(|_| false), Flush::GaveUp(2));
        assert!(w.is_empty());
        // счёт попыток начинается заново: следующая команда получает свои две секунды
        w.push(Command::Fav);
        assert_eq!(w.flush(|_| false), Flush::Again);
        // удачное выполнение тоже обнуляет счёт
        for _ in 0..PRESS_TRIES * 3 {
            w.push(Command::Next);
            assert_eq!(w.flush(|c| c == Command::Fav), Flush::Again);
            w.clear();
            w.push(Command::Fav);
        }
    }

    // Программа закрывается — ждущие команды забываем.
    #[test]
    fn clear_forgets_waiting_commands() {
        let w = WaitingCommands::new();
        w.push(Command::Next);
        w.clear();
        assert!(w.is_empty());
        assert_eq!(w.flush(|_| panic!("очередь очищена")), Flush::Done);
    }

    #[test]
    fn redo_kinds_have_their_own_marks() {
        let mut bits: Vec<u32> = Redo::ALL.iter().map(|r| r.bit()).collect();
        bits.sort_unstable();
        bits.dedup();
        assert_eq!(bits.len(), Redo::ALL.len(), "две отметки слились бы в одну");
    }

    #[test]
    fn redo_timer_is_started_once_and_everything_is_taken_in_order() {
        let r = Redos::new();
        assert_eq!(r.take(), []);
        // первая отметка заводит таймер, следующие — нет (он уже идёт)
        assert!(r.add(Redo::Updates));
        assert!(!r.add(Redo::Events));
        assert!(!r.add(Redo::Updates));
        // забираем всё сразу, по порядку Redo::ALL и без повторов
        assert_eq!(r.take(), [Redo::Events, Redo::Updates]);
        assert_eq!(r.take(), []);
        // после того как всё забрали, новая отметка снова заводит таймер
        assert!(r.add(Redo::Menu));
        r.forget(Redo::Menu);
        assert_eq!(r.take(), []);
    }
}
