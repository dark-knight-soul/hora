// Запуск самой программы: проверка «только одна копия», главное окно, состояние и цикл сообщений.
use super::{finish_shutdown, main_proc, MAIN_HWND, TASKBAR_MSG};
use crate::app::{autostart_enabled, install_app, migrate_autostart, set_autostart, with_app, App, APP_NAME, CRASH_BALLOON};
use crate::config::Config;
use crate::i18n::tr;
use crate::msg::{post, set_timer, T_RELOAD, T_TRIM, T_UPDATE, WM_OPEN_UI};
use crate::util::{log, wide, wide_os};
use crate::{bg, clock, crash, i18n, setup, update};
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, INVALID_HANDLE_VALUE, RECT, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_LAST_WRITE};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{CreateMutexW, INFINITE};
use windows_sys::Win32::UI::Shell::NIM_ADD;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Имя класса главного окна: по нему вторая копия программы находит первую.
/// Прежнее название программы (WallClock) в этом имени и в имени мьютекса ниже оставлено нарочно:
/// по ним новая версия и установщик находят ещё работающую старую. Переименуешь — при обновлении
/// запустятся две копии сразу.
const MAIN_CLASS: &str = "WallClockMain";

/// Запустить программу и работать до выхода. dir — папка программы, cfg_path — её config.ini,
/// after_crash — это перезапуск после падения.
pub(crate) fn run(dir: &Path, cfg_path: &Path, after_crash: bool) {
    if another_copy_running(after_crash) {
        return;
    }
    let cache = dir.join("cache");
    let _ = std::fs::create_dir_all(&cache);
    let first_run = !cfg_path.exists();
    let cfg = Config::load(cfg_path);
    let Some((hwnd, hinst)) = create_main_window() else { return };
    // Запоминаем окно сразу: подписка на события рабочего стола ставится уже в первом tick_clock,
    // и её обработчик заводит таймер на это окно. С пустым номером получился бы таймер потока,
    // который некому остановить.
    MAIN_HWND.store(hwnd as isize, Relaxed);

    i18n::set_lang(cfg.ui_lang);
    let mut app = App::new(hwnd, hinst, cfg, cfg_path.to_path_buf(), cache);
    // Номер сообщения «Explorer перезапустился» нужен оконной процедуре и тогда, когда состояние занято, —
    // поэтому он лежит не в состоянии, а в отдельной ячейке.
    // SAFETY: строка заканчивается нулём (util::wide) и живёт до конца вызова.
    TASKBAR_MSG.store(unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) }, Relaxed);
    prepare(&mut app, first_run);
    install_app(app);
    with_app(|a| {
        let rects: Vec<RECT> = clock::monitors().iter().map(|m| m.rect).collect();
        if bg::is_fresh(a.cache(), &rects) {
            a.clock.bg_updated(usize::MAX, None);
        }
        a.tick_clock();
        a.request_bg();
        a.schedule_wallpaper();
        a.start_weather();
    });
    log("запуск");
    set_timer(hwnd, T_TRIM, 3000);
    message_loop(hwnd, dir);
    // окно закрыто; если в тот миг состояние было занято, живые обои и часы убираем сейчас
    finish_shutdown();
}

/// Только одна копия программы: если она уже работает — просим её показать окно настроек и уходим.
fn another_copy_running(after_crash: bool) -> bool {
    // SAFETY: имя — строка с нулём на конце, живёт до конца вызова; атрибуты защиты не нужны (null).
    // Описатель нарочно не закрываем: он и есть отметка «программа запущена», пока жив процесс.
    // GetLastError читается сразу за CreateMutexW, между ними других вызовов Windows нет.
    let exists = unsafe {
        CreateMutexW(std::ptr::null(), 0, wide("Local\\WallClock_SingleInstance").as_ptr());
        GetLastError() == ERROR_ALREADY_EXISTS
    };
    match second_copy(exists, after_crash) {
        SecondCopy::No => return false,
        SecondCopy::LeaveQuietly => return true,
        SecondCopy::AskFirstToOpen => {}
    }
    // SAFETY: имя класса — строка с нулём на конце; заголовок не важен (null). AllowSetForegroundWindow принимает число.
    unsafe {
        let other = FindWindowW(wide(MAIN_CLASS).as_ptr(), std::ptr::null());
        if !other.is_null() {
            AllowSetForegroundWindow(u32::MAX); // ASFW_ANY — пусть первая копия выведет окно вперёд
            post(other, WM_OPEN_UI, 0, 0);
        }
    }
    true
}

/// Что делать при запуске, если программа, возможно, уже работает.
#[derive(Debug, PartialEq)]
enum SecondCopy {
    /// Мы единственная копия — работаем.
    No,
    /// Копия уже есть, а нас запустили после падения — молча уходим (окно настроек не открываем).
    LeaveQuietly,
    /// Копия уже есть, нас запустил пользователь — просим её показать окно настроек и уходим.
    AskFirstToOpen,
}

fn second_copy(already_running: bool, after_crash: bool) -> SecondCopy {
    match (already_running, after_crash) {
        (false, _) => SecondCopy::No,
        (true, true) => SecondCopy::LeaveQuietly,
        (true, false) => SecondCopy::AskFirstToOpen,
    }
}

/// Включать ли автозапуск самим: только при первом запуске установленной (не переносной) копии
/// и только если он ещё не включён.
fn autostart_on_first_run(installed: bool, enabled: bool) -> bool {
    installed && !enabled
}

/// Создать главное окно (невидимое, нужно только для сообщений). None — не получилось.
fn create_main_window() -> Option<(HWND, HINSTANCE)> {
    // SAFETY: имя класса и заголовок — строки с нулём на конце, живут до конца блока (класс копирует имя себе).
    // main_proc — оконная процедура подходящего вида, она существует всё время работы программы.
    // Значок с номером 1 зашит в exe; `1 as _` — номер ресурса, а не адрес.
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide(MAIN_CLASS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(main_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: LoadIconW(hinst, 1 as _),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);
        let (title, none) = (wide(APP_NAME), std::ptr::null_mut());
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            cls.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            none,
            none,
            hinst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            None
        } else {
            Some((hwnd, hinst))
        }
    }
}

/// Подготовить состояние перед началом работы: настройки, списки, значок, горячие клавиши, обновления.
fn prepare(app: &mut App, first_run: bool) {
    if first_run {
        app.save_cfg();
        // установленная (не переносная) копия при первом запуске сама включает автозапуск —
        // обои и часы должны быть на месте и после перезагрузки; выключается в «Прочее»
        let installed = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.to_path_buf()))
            .map(|d| {
                [false, true]
                    .iter()
                    .any(|all| setup::install_dir(*all).map(|i| setup::same_path(&i, &d)).unwrap_or(false))
            })
            .unwrap_or(false);
        // (не удалось — причину записал сам set_autostart)
        if autostart_on_first_run(installed, autostart_enabled()) && set_autostart(true) {
            log("первый запуск установленной копии — автозапуск включён");
        }
    } else {
        app.remember_cfg_time();
    }
    let _ = std::fs::create_dir_all(app.folder());
    app.load_state();
    app.refresh_lists();
    app.refresh_mon_walls();
    app.tray(NIM_ADD, "Hora");
    app.register_hotkeys();
    if crash::take_new() {
        log("в прошлый раз программа упала — предлагаем сообщить об ошибке");
        CRASH_BALLOON.store(true, Relaxed);
        let text = tr("Программа перезапущена. Нажмите, чтобы сообщить об ошибке на GitHub — это поможет её исправить.");
        app.balloon(tr("Hora закрылась из-за ошибки"), text);
    }
    migrate_autostart();
    update::cleanup(); // остатки прошлого обновления
    if app.cfg.update_check {
        set_timer(app.hwnd(), T_UPDATE, 30_000);
    }
}

/// Цикл сообщений главного потока. Заодно следит за папкой программы: изменился config.ini — перечитать.
fn message_loop(hwnd: HWND, dir: &Path) {
    // SAFETY: путь — строка с нулём на конце, живёт до конца вызова. Описатель слежения проверяется перед
    // использованием и живёт до выхода из программы (отдельно его не закрываем — процесс завершается).
    // В MsgWaitForMultipleObjects передаётся массив ровно из `n` описателей (0 или 1). MSG — структура
    // из чисел и указателей, нулевое заполнение для неё допустимо; её заполняет PeekMessageW.
    unsafe {
        // следим за изменениями config.ini без опроса — система сама разбудит нас
        let watch = FindFirstChangeNotificationW(wide_os(dir.as_os_str()).as_ptr(), 0, FILE_NOTIFY_CHANGE_LAST_WRITE);
        let handles = [watch];
        let n = if watch == INVALID_HANDLE_VALUE || watch.is_null() { 0 } else { 1 };

        let mut msg: MSG = std::mem::zeroed();
        loop {
            let r = MsgWaitForMultipleObjects(n, handles.as_ptr(), 0, INFINITE, QS_ALLINPUT);
            if n == 1 && r == WAIT_OBJECT_0 {
                FindNextChangeNotification(watch);
                set_timer(hwnd, T_RELOAD, 400);
            }
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_QUIT {
                    return;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_copy_leaves_and_first_one_opens_settings() {
        assert_eq!(second_copy(false, false), SecondCopy::No);
        // после падения перезапуск — единственная копия: работает как обычно
        assert_eq!(second_copy(false, true), SecondCopy::No);
        assert_eq!(second_copy(true, false), SecondCopy::AskFirstToOpen);
        // перезапуск после падения, а программу уже запустили руками — окно настроек не выскакивает
        assert_eq!(second_copy(true, true), SecondCopy::LeaveQuietly);
    }

    #[test]
    fn autostart_is_enabled_only_for_installed_copy() {
        assert!(autostart_on_first_run(true, false));
        // уже включён — второй раз не пишем; переносная копия автозапуск сама не включает
        assert!(!autostart_on_first_run(true, true));
        assert!(!autostart_on_first_run(false, false));
        assert!(!autostart_on_first_run(false, true));
    }

    // По этим именам новая версия и установщик находят ещё работающую старую — менять их нельзя.
    #[test]
    fn window_class_keeps_old_name() {
        assert_eq!(MAIN_CLASS, "WallClockMain");
        let src = include_str!("startup.rs");
        assert!(src.contains(r#"wide("Local\\WallClock_SingleInstance")"#));
    }

    // Уборка после цикла сообщений: без неё закрытие при занятом состоянии оставило бы живые обои работать.
    #[test]
    fn shutdown_is_finished_after_message_loop() {
        let src = include_str!("startup.rs");
        let run = &src[src.find("pub(crate) fn run(").unwrap()..src.find("fn another_copy_running").unwrap()];
        let (lp, fin) = (
            run.find("message_loop(hwnd, dir);").unwrap(),
            run.find("finish_shutdown();").unwrap(),
        );
        assert!(lp < fin);
        // номер сообщения TaskbarCreated сохранён до того, как состояние уйдёт в общую ячейку
        assert!(run.find("TASKBAR_MSG.store(").unwrap() < run.find("install_app(app);").unwrap());
    }
}
