// Главное окно программы (невидимое): сюда приходят щелчки по значку в трее, горячие клавиши, таймеры,
// результаты фоновых потоков и системные события. Каждому виду сообщений — свой небольшой обработчик.
mod deferred;
mod startup;
mod timers;

pub(crate) use startup::run;

use crate::app::{tray_icon, with_app, App, CheckResult, DownloadResult, Hotkey, MonWalls, WeatherParcel, CRASH_BALLOON};
use crate::i18n::tr;
use crate::menu::{on_menu, show_menu, After, Command, MenuPick, MON_MENU_MAX};
use crate::msg::*;
use crate::pending::Pending;
use crate::util::{log, wide};
use crate::{crash, live, ui, util, wallpaper};
use deferred::{Deferred, Flush, Leftover, Redo, Redos, Step, WaitingCommands, WaitingPress};
use std::ffi::OsStr;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Shell::{ShellExecuteW, NIM_ADD, NIM_DELETE};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Результат проверки обновлений вместе с тем, как её запускали.
pub(crate) struct CheckedParcel {
    /// Проверяли вручную (кнопкой), а не по таймеру.
    manual: bool,
    /// Что нашли.
    result: CheckResult,
}

/// Результат смены обоев вместе с номером подбора (по нему видно, не опоздал ли ответ).
pub(crate) struct ChangeParcel {
    ticket: u32,
    outcome: wallpaper::Outcome,
}

// Результаты фоновых потоков ждут здесь, если в момент прихода состояние программы было занято (см. pending.rs).
/// Загруженная погода.
pub(crate) static WEATHER_PENDING: Pending<WeatherParcel> = Pending::new();
/// Результат смены обоев.
pub(crate) static WP_PENDING: Pending<ChangeParcel> = Pending::new();
/// Результат проверки обновлений.
pub(crate) static UPD_CHECKED: Pending<CheckedParcel> = Pending::new();
/// Скачанное обновление.
pub(crate) static UPD_READY: Pending<DownloadResult> = Pending::new();
/// Снимок «какие обои на каком мониторе».
pub(crate) static MON_PENDING: Pending<MonWalls> = Pending::new();

// мониторы, чей фон обновился, пока состояние программы было занято (передаём при повторной попытке)
pub(crate) static BG_PENDING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Готовый фон надо показать, даже если он не изменился (обои ставили заново после закрытого стола).
pub(crate) static BG_FORCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Системные события, ждущие свободного состояния (см. deferred.rs).
static DEFERRED: Deferred = Deferred::new();
/// Уборка при выходе, которую не удалось сделать в момент закрытия окна.
static SHUTDOWN: Leftover = Leftover::new();
/// Горячая клавиша, нажатая при занятом состоянии.
static HOTKEY_WAITING: WaitingPress = WaitingPress::new();
/// Щелчок по значку в трее (открыть меню), сделанный при занятом состоянии.
static MENU_WAITING: WaitingPress = WaitingPress::new();
/// Команды меню (из трея и из окна настроек), выбранные при занятом состоянии.
static COMMANDS_WAITING: WaitingCommands = WaitingCommands::new();
/// Что ждёт повтора по таймеру T_RETRY (см. later).
static REDO: Redos = Redos::new();
/// Номер сообщения «Explorer перезапустился» (TaskbarCreated). Хранится отдельно от состояния программы:
/// узнавать это сообщение нужно и тогда, когда состояние занято, — иначе значок не вернулся бы в трей.
pub(crate) static TASKBAR_MSG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Щёлкнули по всплывающему уведомлению у значка (NIN_BALLOONUSERCLICK = WM_USER + 5).
const NIN_BALLOONUSERCLICK: u32 = 0x405;

/// ShellExecuteW сообщает об успехе числом больше 32; всё, что не больше, — код ошибки
/// (2 — файла нет, 5 — нет доступа, 31 — нет программы для такого файла и т. д.).
fn shell_opened(code: usize) -> bool {
    code > 32
}

/// Открыть файл, папку или ссылку так, как это сделал бы двойной щелчок в проводнике.
/// false — не открылось (причина уже записана в журнал).
fn shell_open(hwnd: HWND, target: &OsStr) -> bool {
    // SAFETY: обе строки заканчиваются нулём (util::wide / wide_os) и живут до конца вызова;
    // остальные указатели — null, так для ShellExecuteW можно.
    let code = unsafe {
        ShellExecuteW(
            hwnd,
            wide("open").as_ptr(),
            util::wide_os(target).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as usize;
    let ok = shell_opened(code);
    if !ok {
        log(&format!("не открылось {} (код {code})", target.to_string_lossy()));
    }
    ok
}

/// Открыть файл, папку или ссылку по просьбе пользователя (пункт меню, кнопка, горячая клавиша).
/// Не открылось (папки или файла уже нет, нет программы для такого файла) — говорим об этом
/// уведомлением у значка, а не молчим: иначе пункт меню будто «не нажался».
/// `hwnd` — окно, от имени которого открываем.
pub(crate) fn open_or_tell(hwnd: HWND, target: &OsStr) {
    if !shell_open(hwnd, target) {
        let what = target.to_string_lossy().into_owned();
        // состояние занято — уведомления не будет, но запись в журнале уже есть
        with_app(|a| a.balloon(tr("Не удалось открыть"), &what));
    }
}

/// Закрыть главное окно — с этого начинается выход из программы (дальше придёт WM_DESTROY).
fn close_window(hwnd: HWND) {
    // SAFETY: DestroyWindow вызывается из потока, создавшего окно (все обработчики работают в нём);
    // для уже закрытого окна он просто вернёт ошибку.
    unsafe { DestroyWindow(hwnd) };
}

/// Состояние программы занято — сделать `what` чуть позже (по общему таймеру T_RETRY, через RETRY_MS).
fn later(hwnd: HWND, what: Redo) {
    if REDO.add(what) {
        set_timer(hwnd, T_RETRY, RETRY_MS);
    }
}

/// Выйти из программы: закрыть главное окно. Команды, ждавшие свободного состояния, уже не нужны.
fn quit() {
    COMMANDS_WAITING.clear();
    close_window(main_window());
}

/// Выполнить команду меню — из трея или из окна настроек. Some — выполнена; в ответе то, что осталось
/// сделать, когда состояние уже отпущено (см. finish_command). None — состояние программы занято:
/// команда запомнена, главное окно выполнит её чуть позже само (и само откроет файл или закроет программу).
fn run_command(cmd: Command) -> Option<After> {
    // если что-то уже ждёт, новая команда встаёт следом: порядок нажатий не меняем
    if COMMANDS_WAITING.is_empty() {
        if let Some(after) = with_app(|a| on_menu(a, cmd)) {
            return Some(after);
        }
    }
    COMMANDS_WAITING.push(cmd);
    later(main_window(), Redo::Commands);
    None
}

/// Довести команду до конца, когда состояние программы уже отпущено: открыть файл или окно настроек,
/// выйти из программы. `hwnd` — окно, от имени которого открываем файл.
fn finish_command(hwnd: HWND, after: After) {
    match after {
        After::Nothing => {}
        After::Open(p) => open_or_tell(hwnd, p.as_os_str()),
        After::Settings => ui::open(),
        After::Quit => quit(),
    }
}

/// Окно настроек просит выполнить команду (кнопка, переключатель, выбор из списка) — тем же путём,
/// что и пункт меню в трее. Окно настроек не зовёт главное окно напрямую, а присылает сообщение:
/// так у окна настроек нет зависимости от главного окна.
fn on_ui_command(hwnd: HWND, id: WPARAM) {
    let Some(cmd) = Command::from_id(id) else { return };
    // None — состояние занято: команда встала в очередь, её доделает retry_commands
    if let Some(after) = run_command(cmd) {
        finish_command(hwnd, after);
        // окно настроек показывает результат (finish_command мог и закрыть программу — тогда окна уже нет)
        ui::command_done(cmd);
    }
}

/// Повтор (Redo::Commands): ещё раз попробовать выполнить команды меню, выбранные при занятом состоянии.
pub(super) fn retry_commands(hwnd: HWND) {
    let result = COMMANDS_WAITING.flush(|cmd| match with_app(|a| on_menu(a, cmd)) {
        Some(after) => {
            finish_command(hwnd, after);
            // окно настроек показывает результат так же, как после обычного нажатия
            ui::command_done(cmd);
            true
        }
        None => false,
    });
    match result {
        Flush::Done => {}
        Flush::Again => later(hwnd, Redo::Commands),
        Flush::GaveUp(n) => log(&format!(
            "команды меню не выполнены ({n}): программа была занята дольше двух секунд"
        )),
    }
}

/// Общий приём для результатов фоновых потоков: посылку из сообщения — в ячейку, а из ячейки — обработчику,
/// если состояние программы свободно. Если занято — результат остаётся в ячейке, а повтор `retry` через 200 мс
/// пришлёт это же сообщение ещё раз (уже без посылки). Возвращает ответ обработчика, если он отработал.
fn deliver<P: 'static, T, R>(
    hwnd: HWND,
    lp: LPARAM,
    cell: &Pending<T>,
    retry: Redo,
    wrap: impl FnOnce(P) -> T,
    handle: impl FnOnce(&mut App, T) -> R,
) -> Option<R> {
    if !cell.accept(lp, wrap) {
        return None;
    }
    match with_app(|a| cell.take().map(|v| handle(a, v))) {
        Some(done) => done,
        None => {
            later(hwnd, retry);
            None
        }
    }
}

/// Системное событие (биты из deferred.rs): выполнить сразу, а если состояние занято — запомнить
/// и выполнить чуть позже. Так обрабатываются все события, которые нельзя терять.
fn system_event(hwnd: HWND, events: u32) {
    DEFERRED.add(events);
    flush_deferred(hwnd);
}

/// Выполнить накопленные системные события, если состояние свободно; иначе — повтор (Redo::Events).
pub(super) fn flush_deferred(hwnd: HWND) {
    let again = DEFERRED.flush(|todo| with_app(|a| run_steps(a, hwnd, &deferred::steps(todo))).is_some());
    if again {
        later(hwnd, Redo::Events);
    }
}

/// Выполнить действия с состоянием программы по списку (см. deferred::steps).
fn run_steps(a: &mut App, hwnd: HWND, steps: &[Step]) {
    for step in steps {
        match step {
            Step::TrayAdd => a.tray(NIM_ADD, "Hora"),
            Step::ClockDestroy => a.clock.destroy(),
            Step::RequestBg => a.request_bg(),
            Step::RefreshMonWalls => a.refresh_mon_walls(),
            Step::TickClock => a.tick_clock(),
            Step::ScheduleWallpaper => a.schedule_wallpaper(),
            Step::StartWeather => a.start_weather(),
            Step::TrimLater => set_timer(hwnd, T_TRIM, 3000),
        }
    }
}

/// Оконная процедура главного окна.
///
/// # Safety
/// Вызывать её должна только Windows (через DispatchMessageW) — с настоящим окном и параметрами сообщения.
// SAFETY: сама функция опасных действий не делает: lParam как указатель здесь не читается (результаты потоков
// принимаются только как посылки util::parcel_take), а всё неразобранное уходит в DefWindowProcW без изменений.
pub(crate) unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => on_tray(hwnd, lp as u32),
        // горячие клавиши — как одноимённые пункты меню
        WM_HOTKEY => on_hotkey(hwnd, wp as i32, 0),
        // как с обоями: результат — в ячейку, забираем, когда состояние программы свободно
        WM_UPDATE_CHECKED => {
            deliver(
                hwnd,
                lp,
                &UPD_CHECKED,
                Redo::Updates,
                |result: CheckResult| CheckedParcel { manual: wp != 0, result },
                |a, c| a.update_checked(c.manual, c.result),
            );
        }
        WM_UPDATE_READY => {
            if deliver(hwnd, lp, &UPD_READY, Redo::Updates, |r: DownloadResult| r, |a, r| a.update_ready(r)) == Some(true) {
                close_window(hwnd); // закрываемся — новая версия встанет на место и запустится
            }
        }
        WM_MON_WALLS => on_mon_walls(hwnd, lp),
        WM_WP_DONE => {
            deliver(
                hwnd,
                lp,
                &WP_PENDING,
                Redo::Wallpaper,
                |outcome: wallpaper::Outcome| ChangeParcel {
                    ticket: wp as u32,
                    outcome,
                },
                |a, c| a.change_done(c.ticket, c.outcome),
            );
        }
        WM_TIMER => timers::on_timer(hwnd, wp),
        WM_WEATHER_DONE => {
            deliver(
                hwnd,
                lp,
                &WEATHER_PENDING,
                Redo::Weather,
                |r: WeatherParcel| r,
                |a, w| a.weather_done(w.lat, w.lon, w.result),
            );
        }
        // процесс живых обоев прислал новости: показать или убрать слои поверх окон часов
        live::WM_LIVE => on_live(hwnd),
        WM_OPEN_UI => ui::open(),
        WM_UI_NEWS => match UiNews::from_wp(wp) {
            Some(UiNews::Refresh) => ui::refresh(),
            Some(UiNews::BgChanged) => ui::bg_changed(),
            None => {}
        },
        WM_UI_COMMAND => on_ui_command(hwnd, wp),
        WM_BG_DONE => on_bg_done(hwnd, wp, lp),
        WM_DISPLAYCHANGE | WM_DPICHANGED => on_display_change(hwnd),
        // перевели часы — показать новое время сразу, не дожидаясь следующей минуты
        WM_TIMECHANGE => system_event(hwnd, deferred::CLOCK),
        WM_SETTINGCHANGE => on_setting_change(hwnd, wp as u32),
        WM_POWERBROADCAST => {
            on_power(hwnd, wp as u32);
            return 1;
        }
        WM_DESTROY => on_destroy(hwnd),
        _ => {
            if on_taskbar_created(hwnd, msg) {
                return 0;
            }
            // SAFETY: параметры переданы дальше ровно такими, какими их прислала Windows.
            return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
        }
    }
    0
}

/// Что открыть по щелчку на всплывающем уведомлении.
#[derive(Debug, PartialEq)]
enum BalloonClick {
    /// Последнее уведомление было о падении — открыть страницу «сообщить об ошибке».
    CrashReport,
    /// Уведомление о новой версии — открыть раздел настроек с обновлениями.
    UpdatesPage,
}

fn balloon_click(crash_balloon: bool) -> BalloonClick {
    if crash_balloon {
        BalloonClick::CrashReport
    } else {
        BalloonClick::UpdatesPage
    }
}

/// Значок в трее: what — что с ним сделали (сообщение мыши или уведомления).
fn on_tray(hwnd: HWND, what: u32) {
    match what {
        WM_RBUTTONUP | WM_CONTEXTMENU => open_tray_menu(hwnd, 0),
        // щелчок по значку — окно настроек
        WM_LBUTTONUP => ui::open(),
        NIN_BALLOONUSERCLICK => match balloon_click(CRASH_BALLOON.swap(false, Relaxed)) {
            BalloonClick::CrashReport => open_or_tell(hwnd, OsStr::new(&crash::issue_url())),
            BalloonClick::UpdatesPage => ui::open_page(ui::P_MISC),
        },
        _ => {}
    }
}

/// Показать меню значка и выполнить выбранный пункт. attempt — какая это попытка (первая — 0).
/// Раньше при занятом состоянии меню просто не открывалось — будто по значку не щёлкали.
fn open_tray_menu(hwnd: HWND, attempt: u32) {
    // эта попытка заменяет ту, что ждала (если была): два меню сразу не открываем
    REDO.forget(Redo::Menu);
    MENU_WAITING.take();
    match show_menu(hwnd) {
        MenuPick::Command(cmd) => {
            if let Some(after) = run_command(cmd) {
                finish_command(hwnd, after);
            }
        }
        MenuPick::Nothing => {}
        // состояние занято — щелчок не теряем: попробуем через мгновение (но не дольше пары секунд)
        MenuPick::Busy if MENU_WAITING.keep(MENU_PRESS, attempt) => {
            later(hwnd, Redo::Menu);
            return;
        }
        MenuPick::Busy => log("меню значка не открыто: программа была занята дольше двух секунд"),
    }
    // меню строит картинки-значки для пунктов — после него вернём системе лишнюю память
    set_timer(hwnd, T_TRIM, 3000);
}

/// Условный номер «нажатия» для щелчка по значку (у горячих клавиш номера свои; 0 значит «никто не ждёт»).
const MENU_PRESS: i32 = 1;

/// Повтор (Redo::Menu): ещё раз попробовать открыть меню значка.
pub(super) fn retry_menu(hwnd: HWND) {
    if let Some((_, attempt)) = MENU_WAITING.take() {
        open_tray_menu(hwnd, attempt);
    }
}

/// Команда меню для горячей клавиши. `under` — монитор под курсором (когда обои на мониторах разные):
/// «в избранное» и «не нравится» относятся тогда к его обоям. None — у клавиши нет команды меню
/// («открыть окно настроек» выполняется отдельно).
fn hotkey_command(key: Hotkey, under: Option<usize>) -> Option<Command> {
    // в меню помещается только MON_MENU_MAX мониторов — для остальных действие общее
    let under = under.filter(|i| *i < MON_MENU_MAX);
    match key {
        Hotkey::Next => Some(Command::Next),
        Hotkey::Fav => Some(under.map_or(Command::Fav, Command::FavMon)),
        Hotkey::Ban => Some(under.map_or(Command::Ban, Command::BanMon)),
        Hotkey::Open => None,
    }
}

/// Горячая клавиша: id — её номер (см. app::Hotkey), attempt — какая это попытка (первая — 0).
fn on_hotkey(hwnd: HWND, id: i32, attempt: u32) {
    let Some(key) = Hotkey::from_id(id) else { return };
    if key == Hotkey::Open {
        // открыть окно настроек (или вывести вперёд; по горячей клавише Windows разрешает это сама)
        ui::open();
        return;
    }
    // «в избранное» и «не нравится» — для обоев того монитора, где сейчас курсор мыши
    let done = with_app(|a| hotkey_command(key, a.monitor_under_cursor()).map(|cmd| on_menu(a, cmd)));
    match done {
        Some(after) => {
            if let Some(After::Open(p)) = after {
                open_or_tell(hwnd, p.as_os_str());
            }
            ui::refresh();
        }
        // состояние занято — нажатие не теряем: попробуем через мгновение (но не дольше пары секунд)
        None if HOTKEY_WAITING.keep(id, attempt) => later(hwnd, Redo::Hotkey),
        None => log("горячая клавиша не выполнена: программа была занята дольше двух секунд"),
    }
}

/// Повтор (Redo::Hotkey): ещё раз попробовать выполнить горячую клавишу, нажатую при занятом состоянии.
pub(super) fn retry_hotkey(hwnd: HWND) {
    if let Some((id, attempt)) = HOTKEY_WAITING.take() {
        on_hotkey(hwnd, id, attempt);
    }
}

/// Фоновый поток узнал у Windows, какие обои на каком мониторе.
fn on_mon_walls(hwnd: HWND, lp: LPARAM) {
    let done = deliver(hwnd, lp, &MON_PENDING, Redo::MonWalls, |w: MonWalls| w, |a, w| a.set_mon_walls(w));
    if done.is_some() {
        ui::refresh();
    }
}

/// Процесс живых обоев прислал новости.
fn on_live(hwnd: HWND) {
    let done = with_app(|a| a.pump_live());
    if done.is_none() {
        later(hwnd, Redo::Live);
    }
}

/// Фон под часами готов: mask — какие мониторы обновились (бит на монитор), force ≠ 0 — показать в любом случае.
/// Если состояние занято, биты копятся в BG_PENDING / BG_FORCE до повторной попытки.
fn on_bg_done(hwnd: HWND, mask: usize, force: LPARAM) {
    BG_PENDING.fetch_or(mask, Relaxed);
    if force != 0 {
        BG_FORCE.store(true, Relaxed);
    }
    let mask = BG_PENDING.load(Relaxed);
    let force = BG_FORCE.load(Relaxed);
    if with_app(|a| a.bg_done(mask, force)).is_some() {
        BG_PENDING.fetch_and(!mask, Relaxed);
        BG_FORCE.store(false, Relaxed);
    } else {
        later(hwnd, Redo::Background);
    }
}

/// Поменялись экраны или масштаб: новый фон, свежий снимок обоев по мониторам, часы заново.
fn on_display_change(hwnd: HWND) {
    system_event(hwnd, deferred::BG);
}

/// Какие события несёт смена системной настройки `what` (SPI_…): 0 — нас она не касается.
fn setting_events(what: u32) -> u32 {
    match what {
        // обои поменялись (возможно, другой программой) — обновим фон и часы
        SPI_SETDESKWALLPAPER => deferred::BG,
        // рабочая область (панель задач переехала или изменила размер) — часы встанут на новое место
        SPI_SETWORKAREA => deferred::CLOCK,
        _ => 0,
    }
}

/// Поменялась системная настройка; what — какая именно (SPI_…).
fn on_setting_change(hwnd: HWND, what: u32) {
    let events = setting_events(what);
    if events != 0 {
        system_event(hwnd, events);
    }
}

/// Питание: компьютер проснулся — часы, таймер обоев и погода заново.
fn on_power(hwnd: HWND, event: u32) {
    if event == PBT_APMRESUMEAUTOMATIC {
        system_event(hwnd, deferred::RESUME);
    }
}

/// Уборка при выходе, для которой нужно состояние программы.
fn shutdown(a: &mut App) {
    a.stop_live(); // процесс живых обоев уберёт свои слои и закроется
    a.clock.destroy();
}

/// Окно закрывается: убрать значок, остановить живые обои и часы, завершить цикл сообщений.
fn on_destroy(hwnd: HWND) {
    ui::close();
    // Значок убираем напрямую, без состояния программы: если оно в этот миг занято, значок иначе
    // остался бы в трее «призраком» до первого наведения мыши.
    tray_icon(hwnd, NIM_DELETE, "");
    // Остальную уборку, если состояние занято, доделает finish_shutdown после цикла сообщений.
    SHUTDOWN.run_or_keep(|| with_app(shutdown).is_some());
    // SAFETY: PostQuitMessage только кладёт WM_QUIT в очередь текущего потока.
    unsafe { PostQuitMessage(0) };
}

/// Цикл сообщений закончился: доделать уборку, если в момент закрытия окна состояние было занято.
pub(super) fn finish_shutdown() {
    if !SHUTDOWN.finish(|| with_app(shutdown).is_some()) {
        log("выход: не удалось остановить живые обои и убрать часы — состояние программы занято");
    }
}

/// Это сообщение «Explorer перезапустился»? `registered` — номер, который Windows выдала для TaskbarCreated
/// (0 — зарегистрировать не удалось, такого сообщения не ждём).
fn is_taskbar_created(msg: u32, registered: u32) -> bool {
    registered != 0 && msg == registered
}

/// Explorer перезапустился (сообщение TaskbarCreated) — возвращаем значок и часы. false — сообщение не то.
fn on_taskbar_created(hwnd: HWND, msg: u32) -> bool {
    if !is_taskbar_created(msg, TASKBAR_MSG.load(Relaxed)) {
        return false;
    }
    system_event(hwnd, deferred::TASKBAR);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkeys_map_to_menu_commands() {
        assert_eq!(hotkey_command(Hotkey::Next, None), Some(Command::Next));
        assert_eq!(hotkey_command(Hotkey::Fav, None), Some(Command::Fav));
        assert_eq!(hotkey_command(Hotkey::Ban, None), Some(Command::Ban));
        // «открыть окно» — не команда меню
        assert_eq!(hotkey_command(Hotkey::Open, None), None);
        assert_eq!(hotkey_command(Hotkey::Open, Some(0)), None);
    }

    #[test]
    fn hotkeys_act_on_monitor_under_cursor() {
        // обои на мониторах разные: «в избранное» и «не нравится» — про монитор под курсором
        assert_eq!(hotkey_command(Hotkey::Fav, Some(0)), Some(Command::FavMon(0)));
        assert_eq!(hotkey_command(Hotkey::Fav, Some(2)), Some(Command::FavMon(2)));
        assert_eq!(hotkey_command(Hotkey::Ban, Some(1)), Some(Command::BanMon(1)));
        // «следующие обои» от курсора не зависят
        assert_eq!(hotkey_command(Hotkey::Next, Some(1)), Some(Command::Next));
        // монитор, которому в меню места нет, — общее действие (иначе номер команды попал бы в чужой пункт)
        assert_eq!(hotkey_command(Hotkey::Fav, Some(MON_MENU_MAX)), Some(Command::Fav));
        assert_eq!(hotkey_command(Hotkey::Ban, Some(MON_MENU_MAX + 3)), Some(Command::Ban));
        assert_eq!(
            hotkey_command(Hotkey::Fav, Some(MON_MENU_MAX - 1)),
            Some(Command::FavMon(MON_MENU_MAX - 1))
        );
    }

    #[test]
    fn balloon_click_opens_report_or_updates() {
        assert_eq!(balloon_click(true), BalloonClick::CrashReport);
        assert_eq!(balloon_click(false), BalloonClick::UpdatesPage);
    }

    #[test]
    fn setting_change_events() {
        assert_eq!(setting_events(SPI_SETDESKWALLPAPER), deferred::BG);
        assert_eq!(setting_events(SPI_SETWORKAREA), deferred::CLOCK);
        // прочие настройки (звуки, мышь, …) нас не касаются
        for what in [0, SPI_SETMOUSE, SPI_SETNONCLIENTMETRICS, u32::MAX] {
            assert_eq!(setting_events(what), 0);
        }
        // смена обоев — это и фон, и снимок обоев, и часы; рабочая область — только часы
        assert_eq!(
            deferred::steps(setting_events(SPI_SETDESKWALLPAPER)),
            [Step::RequestBg, Step::RefreshMonWalls, Step::TickClock]
        );
        assert_eq!(deferred::steps(setting_events(SPI_SETWORKAREA)), [Step::TickClock]);
    }

    // Сообщение «Explorer перезапустился» узнаётся без состояния программы: раньше при занятом
    // состоянии номер читался как 0, сообщение считалось чужим — и значок в трей не возвращался.
    // Раньше ответ ShellExecuteW не проверялся: файл не открылся — а программа молчала.
    #[test]
    fn shell_answer_above_32_means_opened() {
        // коды ошибок: нет памяти, нет файла, нет пути, нет доступа, нет программы для такого файла
        for code in [0, 2, 3, 5, 8, 26, 31, 32] {
            assert!(!shell_opened(code), "код {code} — это ошибка");
        }
        // всё, что больше 32, — успех (обычно 42, но это может быть и описатель)
        for code in [33, 42, 0x0040_0000, usize::MAX] {
            assert!(shell_opened(code), "код {code} — это успех");
        }
    }

    #[test]
    fn taskbar_created_is_recognised_by_number_alone() {
        assert!(is_taskbar_created(0xC123, 0xC123));
        assert!(!is_taskbar_created(0xC124, 0xC123));
        assert!(!is_taskbar_created(WM_TIMER, 0xC123));
        // зарегистрировать сообщение не удалось — ничего за него не принимаем (даже сообщение с номером 0)
        assert!(!is_taskbar_created(0, 0));
        assert!(!is_taskbar_created(0xC123, 0));
    }
}
