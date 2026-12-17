// Установка и удаление Hora без сторонних программ.
//
// Установщик — это та же программа, только файл называется HoraSetup.exe: увидев «setup» в имени,
// она спрашивает, для кого ставить, и копирует себя как Hora.exe:
//   • «только для меня» — в %LOCALAPPDATA%\Programs\Hora, права администратора не нужны;
//   • «для всех пользователей» — в Program Files (Windows попросит подтвердить права).
// Создаёт ярлык в меню «Пуск» и запись в «Параметры → Приложения», откуда программу можно удалить
// (Hora.exe --uninstall). Настройки установленной версии лежат в %LOCALAPPDATA%\Hora у каждого пользователя.
//
// Тихий режим (для winget и администраторов) — без единого окна, итог только в коде выхода:
//   HoraSetup.exe --silent               — для себя;
//   HoraSetup.exe --silent --all-users   — для всех (нужны права администратора);
//   Hora.exe --uninstall --silent        — удалить (настройки пользователя остаются).

use crate::i18n::tr;
use crate::update::{lock_file, put_in_place, read_locked, Retry};
use crate::util::{log, wide};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TITLE: &str = "Установка Hora";
/// Заголовок окон удаления: у них своя надпись, а не «Установка».
const TITLE_UNINSTALL: &str = "Удаление Hora";
const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Hora";
use crate::app::RUN_KEY;
const ID_ME: i32 = 101;
const ID_ALL: i32 = 102;

/// Это установщик? (файл называется HoraSetup.exe или похоже)
pub fn is_setup_exe() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| is_setup_name(&n.to_string_lossy())))
        .unwrap_or(false)
}

/// Имя файла похоже на установщик: в имени (без расширения) есть «setup», регистр букв не важен.
/// Браузер при повторной загрузке даёт имя вроде «HoraSetup (1).exe» — оно тоже подходит.
fn is_setup_name(file_name: &str) -> bool {
    Path::new(file_name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase().contains("setup"))
        .unwrap_or(false)
}

// ---------------- окна-диалоги (стандартный TaskDialog Windows) ----------------

type TaskDialogFn = unsafe extern "system" fn(
    *const windows_sys::Win32::UI::Controls::TASKDIALOGCONFIG,
    *mut i32,
    *mut i32,
    *mut windows_sys::core::BOOL,
) -> i32;

/// TaskDialogIndirect берём из comctl32 версии 6 — подгружаем по требованию, чтобы сама программа
/// запускалась, даже если с диалогами что-то не так.
///
/// Имя библиотеки — короткое, и это нарочно. Шестая версия лежит не в System32, а в хранилище
/// WinSxS, и выбирает её манифест нашего exe (build.rs: Microsoft.Windows.Common-Controls 6.0.0.0):
/// Windows подставляет этот путь по короткому имени ещё до всякого поиска по папкам. Полный путь к
/// System32\comctl32.dll загрузил бы пятую версию, в которой TaskDialogIndirect нет (проверено).
/// А чтобы без манифеста (если он когда-нибудь потеряется при сборке) библиотека не искалась в
/// папке рядом с exe — там «Загрузки», куда файл может подложить кто угодно, — поиск ограничен
/// папкой System32 (load_system_dll): выбору шестой версии по манифесту это не мешает (проверено
/// тестом task_dialog_comes_from_common_controls_6), а без манифеста загрузится пятая версия из
/// System32, функции в ней не окажется, и диалоги станут простыми окнами сообщений.
fn task_dialog_fn() -> Option<TaskDialogFn> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    let lib = crate::util::load_system_dll("comctl32.dll");
    if lib.is_null() {
        return None;
    }
    // SAFETY: lib — загруженная библиотека (пустой указатель отсеян выше), имя функции — строка с
    // нулём на конце. Библиотека после загрузки не выгружается, поэтому адрес функции верен до
    // конца работы программы. Тип TaskDialogFn повторяет описание TaskDialogIndirect из
    // документации Windows.
    unsafe { GetProcAddress(lib, c"TaskDialogIndirect".as_ptr().cast()).map(|f| std::mem::transmute::<_, TaskDialogFn>(f)) }
}

/// Кнопке «для всех» — значок щита (понадобятся права администратора).
// SAFETY: функцию вызывает только сама Windows из TaskDialogIndirect — в том же потоке и только пока
// диалог открыт; hwnd — окно этого диалога. Мы лишь посылаем ему сообщение с двумя числами,
// указателей в нём нет.
unsafe extern "system" fn shield_cb(hwnd: HWND, msg: u32, _wp: WPARAM, _lp: LPARAM, _data: isize) -> i32 {
    if msg == 0 {
        // TDN_CREATED → TDM_SET_BUTTON_ELEVATION_REQUIRED_STATE
        SendMessageW(hwnd, WM_USER + 115, ID_ALL as usize, 1);
    }
    0
}

struct Dialog<'a> {
    title: &'a str, // заголовок окна: TITLE или TITLE_UNINSTALL
    main: &'a str,
    content: &'a str,
    links: &'a [(i32, &'a str)], // большие кнопки-ссылки: (id, «заголовок\nпояснение»)
    common: i32,                 // обычные кнопки: TDCBF_*
    check: Option<(&'a str, bool)>,
    shield: bool,
}

/// Показать диалог. Возвращает (нажатая кнопка, отмечен ли флажок).
fn dialog(d: &Dialog) -> (i32, bool) {
    use windows_sys::Win32::UI::Controls::*;
    let Some(td) = task_dialog_fn() else {
        // запасной вариант — простое окно сообщения
        let text = format!("{}\n\n{}", d.main, d.content);
        let yes_no = d.common & windows_sys::Win32::UI::Controls::TDCBF_YES_BUTTON != 0;
        let style = if yes_no { MB_YESNO } else { MB_OKCANCEL };
        // SAFETY: текст и заголовок — наши строки с нулём на конце; они живут до конца этой строки
        // кода, то есть дольше вызова (окно модальное). Окна-владельца нет — так можно.
        let r = unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                wide(&text).as_ptr(),
                wide(tr(d.title)).as_ptr(),
                style | MB_ICONINFORMATION,
            )
        };
        let b = match r {
            IDYES => IDYES,
            IDOK => d.links.first().map(|l| l.0).unwrap_or(IDOK),
            _ => IDCANCEL,
        };
        return (b, d.check.map(|c| c.1).unwrap_or(false));
    };
    let title = wide(tr(d.title));
    let main = wide(d.main);
    let content = wide(d.content);
    let link_text: Vec<Vec<u16>> = d.links.iter().map(|l| wide(l.1)).collect();
    let buttons: Vec<TASKDIALOG_BUTTON> = d
        .links
        .iter()
        .zip(&link_text)
        .map(|(l, t)| TASKDIALOG_BUTTON {
            nButtonID: l.0,
            pszButtonText: t.as_ptr(),
        })
        .collect();
    let check = d.check.map(|c| wide(c.0));
    // SAFETY: TASKDIALOGCONFIG — структура из чисел и указателей, нулевые байты для неё допустимы
    // (пустой указатель значит «не задано»). Все строки (title, main, content, link_text, check)
    // и массив buttons объявлены выше и живут дольше вызова td, а Windows читает их только во время
    // вызова: диалог модальный, td возвращается после закрытия окна. button и checked — наши
    // переменные на стеке. td — адрес TaskDialogIndirect из comctl32 (см. task_dialog_fn).
    unsafe {
        let mut c: TASKDIALOGCONFIG = std::mem::zeroed();
        c.cbSize = std::mem::size_of::<TASKDIALOGCONFIG>() as u32;
        c.hInstance = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
        c.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION
            | if buttons.is_empty() { 0 } else { TDF_USE_COMMAND_LINKS }
            | if d.check.map(|c| c.1).unwrap_or(false) {
                TDF_VERIFICATION_FLAG_CHECKED
            } else {
                0
            };
        c.dwCommonButtons = d.common;
        c.pszWindowTitle = title.as_ptr();
        c.Anonymous1.pszMainIcon = 1 as _; // значок программы (ресурс 1)
        c.pszMainInstruction = main.as_ptr();
        c.pszContent = content.as_ptr();
        c.cButtons = buttons.len() as u32;
        c.pButtons = if buttons.is_empty() { std::ptr::null() } else { buttons.as_ptr() };
        if let Some(t) = &check {
            c.pszVerificationText = t.as_ptr();
        }
        if d.shield {
            c.pfCallback = Some(shield_cb);
        }
        let (mut button, mut checked) = (0i32, 0 as windows_sys::core::BOOL);
        if td(&c, &mut button, std::ptr::null_mut(), &mut checked) < 0 {
            return (IDCANCEL, false);
        }
        (button, checked != 0)
    }
}

/// Тихий режим: в командной строке есть --silent — никаких окон.
fn silent() -> bool {
    let args: Vec<String> = std::env::args().collect();
    has_silent(&args)
}

/// Среди ключей командной строки есть --silent (в любом регистре)? Первый элемент — путь к самой
/// программе, это не ключ.
fn has_silent(args: &[String]) -> bool {
    args.iter().skip(1).any(|a| a.eq_ignore_ascii_case("--silent"))
}

fn message(title: &str, main: &str, content: &str) {
    if silent() {
        log(&format!("{main}: {content}"));
        return;
    }
    dialog(&Dialog {
        title,
        main,
        content,
        links: &[],
        common: windows_sys::Win32::UI::Controls::TDCBF_OK_BUTTON,
        check: None,
        shield: false,
    });
}

// ---------------- папки ----------------

fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    // SAFETY: id — ссылка на постоянный GUID из windows-sys. p заполняет Windows: при успехе это
    // строка UTF-16 с нулём на конце в памяти, выделенной системой, — читаем её только до нуля.
    // Освобождаем через CoTaskMemFree ровно один раз и в любом случае (так велит документация).
    unsafe {
        let mut p: windows_sys::core::PWSTR = std::ptr::null_mut();
        // KF_FLAG_CREATE: папки «Programs» в профиле может ещё не быть
        let hr = SHGetKnownFolderPath(id, 0x8000, std::ptr::null_mut(), &mut p);
        let out = if hr >= 0 && !p.is_null() {
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            Some(PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(p, n))))
        } else {
            None
        };
        if !p.is_null() {
            windows_sys::Win32::System::Com::CoTaskMemFree(p as *const _);
        }
        out
    }
}

/// Куда ставить: для себя или для всех.
pub(crate) fn install_dir(all: bool) -> Option<PathBuf> {
    known_folder(if all { &FOLDERID_ProgramFiles } else { &FOLDERID_UserProgramFiles }).map(|p| p.join("Hora"))
}

/// Эта копия — установленная (лежит в папке установки «для себя» или «для всех»), а не переносная.
pub(crate) fn is_installed_copy() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.to_path_buf()))
        .map(|d| {
            [false, true]
                .iter()
                .any(|all| install_dir(*all).map(|i| same_path(&i, &d)).unwrap_or(false))
        })
        .unwrap_or(false)
}

/// Ярлык в меню «Пуск».
fn shortcut_path(all: bool) -> Option<PathBuf> {
    known_folder(if all { &FOLDERID_CommonPrograms } else { &FOLDERID_Programs }).map(|p| p.join("Hora.lnk"))
}

// ---------------- установка ----------------

/// Точка входа установщика (HoraSetup.exe).
pub fn run() {
    let me_dir = install_dir(false).map(|p| p.display().to_string()).unwrap_or_default();
    let all_dir = install_dir(true).map(|p| p.display().to_string()).unwrap_or_default();
    let me = if crate::i18n::en() {
        format!("Just for me\nNo administrator rights needed. Folder: {me_dir}")
    } else {
        format!("Только для меня\nБез прав администратора. Папка: {me_dir}")
    };
    let all = if crate::i18n::en() {
        format!("For all users of this computer\nAdministrator rights required. Folder: {all_dir}")
    } else {
        format!("Для всех пользователей этого компьютера\nНужны права администратора. Папка: {all_dir}")
    };
    loop {
        let (choice, _) = dialog(&Dialog {
            title: TITLE,
            main: tr("Для кого установить Hora?"),
            content: tr("Hora меняет обои, показывает часы и погоду на рабочем столе. Настройки у каждого пользователя свои."),
            links: &[(ID_ME, &me), (ID_ALL, &all)],
            common: windows_sys::Win32::UI::Controls::TDCBF_CANCEL_BUTTON,
            check: None,
            shield: true,
        });
        let ok = match choice {
            ID_ME => install(false),
            ID_ALL => match install_all_elevated("--install-all") {
                Some(0) => true,
                Some(_) => false, // ошибку уже показал процесс с правами администратора
                None => continue, // отказались подтверждать права — спросим ещё раз
            },
            _ => return,
        };
        if ok {
            finish(choice == ID_ALL);
        }
        return;
    }
}

/// Тихая установка (--silent). Код выхода: 0 — успех, 1 — ошибка (подробности в журнале; если
/// установку запустили уже с правами администратора, журнал не ведётся — остаётся только код),
/// 1602 — не подтвердили права администратора (как у установщиков Windows).
pub fn silent_install(all: bool) -> i32 {
    if all {
        if crate::util::elevated() {
            return install_elevated();
        }
        // Установка поверх закрывает работавшую Hora. Возвращаем её отсюда, из процесса без прав
        // администратора: запусти её помощник с правами — она работала бы с правами администратора.
        // SAFETY: имя класса окна — наша строка с нулём на конце, живёт до конца вызова; заголовок не задан.
        let was_running = unsafe { !FindWindowW(wide("WallClockMain").as_ptr(), std::ptr::null()).is_null() };
        return match install_all_elevated("--install-all --silent") {
            Some(code) => {
                if code == 0 && was_running {
                    if let Some(dir) = install_dir(true) {
                        let _ = std::process::Command::new(dir.join("Hora.exe")).current_dir(&dir).spawn();
                    }
                }
                code as i32
            }
            None => 1602,
        };
    }
    // если Hora работала (обновление поверх), после замены запустим её снова
    // SAFETY: имя класса окна — наша строка с нулём на конце, живёт до конца вызова; заголовок не задан
    let was_running = unsafe { !FindWindowW(wide("WallClockMain").as_ptr(), std::ptr::null()).is_null() };
    if !install(false) {
        return 1;
    }
    if was_running {
        if let Some(dir) = install_dir(false) {
            let _ = std::process::Command::new(dir.join("Hora.exe")).current_dir(&dir).spawn();
        }
    }
    0
}

/// Вызывается с правами администратора (HoraSetup.exe --install-all). Код выхода: 0 — успех.
pub fn install_elevated() -> i32 {
    if install(true) {
        0
    } else {
        1
    }
}

fn install(all: bool) -> bool {
    match try_install(all) {
        Ok(()) => true,
        Err(e) => {
            log(&format!("установка не удалась: {e}"));
            message(TITLE, tr("Не удалось установить Hora"), &e);
            false
        }
    }
}

/// Установка ждёт закрывающуюся программу до 5 секунд (её только что попросили закрыться).
const INSTALL_RETRY: Retry = Retry {
    tries: 20,
    pause: std::time::Duration::from_millis(250),
};

/// Запросить права администратора для установки «для всех». Пока висит запрос и идёт установка,
/// свой файл держим под замком: Windows запустит с правами администратора файл по нашему пути, а
/// лежит он в папке пользователя («Загрузки») — без замка его за это время можно переименовать и
/// подложить на его место другой. Замок не взялся (файл держит другая программа) — установке это
/// не мешает: процесс с правами администратора всё равно берёт свой файл под замок сам.
fn install_all_elevated(args: &str) -> Option<u32> {
    let _lock = std::env::current_exe().ok().and_then(|me| lock_file(&me).ok());
    run_elevated(args)
}

/// Взять файл установщика под замок и прочитать его через этот замок. Файл может быть ненадолго
/// занят (его только что скачали, и его проверяет антивирус) — несколько попыток.
fn read_installer(me: &Path, retry: Retry) -> Result<(std::fs::File, Vec<u8>), String> {
    let mut last = String::new();
    for attempt in 0..retry.tries.max(1) {
        if attempt > 0 {
            std::thread::sleep(retry.pause);
        }
        match read_locked(me) {
            Ok(got) => return Ok(got),
            Err(e) => last = e.to_string(),
        }
    }
    Err(if crate::i18n::en() {
        format!("could not read the installer file: {last}")
    } else {
        format!("не удалось прочитать файл установщика: {last}")
    })
}

/// Положить программу (data — содержимое установщика) в папку dir как Hora.exe. Возвращает путь
/// к ней. Прежний Hora.exe при неудаче остаётся цел (см. put_in_place).
fn place_program(data: &[u8], dir: &Path, retry: Retry) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| {
        if crate::i18n::en() {
            format!("could not create the folder {}: {e}", dir.display())
        } else {
            format!("не удалось создать папку {}: {e}", dir.display())
        }
    })?;
    let exe = dir.join("Hora.exe");
    // Файл может быть ещё занят только что закрытой программой — несколько попыток. Пишется
    // только содержимое: метка «скачано из интернета» (поток Zone.Identifier) на установленную
    // программу не переходит, стирать её не нужно (иначе были бы предупреждения при автозапуске).
    put_in_place(data, &exe, retry).map_err(|e| {
        if crate::i18n::en() {
            format!("could not copy the program: {}", e.detail())
        } else {
            format!("не удалось скопировать программу: {}", e.detail())
        }
    })?;
    Ok(exe)
}

fn try_install(all: bool) -> Result<(), String> {
    // Первым делом — свой файл под замок, и дальше работаем с тем, что прочитано через замок.
    // Установку «для всех» делает процесс с правами администратора, а файл установщика лежит в
    // папке пользователя: работающий exe Windows даёт переименовать, и на его имя можно подложить
    // другой. Если брать файл по имени уже во время копирования, в Program Files попал бы
    // подложенный. Под замком файл не переименовать, не удалить и не переписать.
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let (_lock, data) = read_installer(&me, INSTALL_RETRY)?;
    let dir = install_dir(all).ok_or(tr("не нашлась папка для программ"))?;
    close_running();
    let exe = place_program(&data, &dir, INSTALL_RETRY)?;
    if let Some(lnk) = shortcut_path(all) {
        if let Err(e) = make_shortcut(&lnk, &exe, &dir) {
            log(&format!("ярлык не создан: {e}"));
        }
    }
    register_uninstall(all, &exe, &dir).map_err(|e| {
        if crate::i18n::en() {
            format!("could not add the program to the installed apps list: {e}")
        } else {
            format!("не удалось записать программу в список установленных: {e}")
        }
    })?;
    log(&format!("Hora установлена в {}", dir.display()));
    Ok(())
}

/// Последний шаг: «готово» и, по желанию, запуск (всегда без прав администратора).
fn finish(all: bool) {
    let Some(dir) = install_dir(all) else { return };
    let (_, start) = dialog(&Dialog {
        title: TITLE,
        main: tr("Hora установлена"),
        content: tr("Ярлык — в меню «Пуск». Удалить программу можно в «Параметры → Приложения»."),
        links: &[],
        common: windows_sys::Win32::UI::Controls::TDCBF_OK_BUTTON,
        check: Some((tr("Запустить Hora"), true)),
        shield: false,
    });
    if start {
        let _ = std::process::Command::new(dir.join("Hora.exe")).current_dir(&dir).spawn();
    }
}

/// Запустить себя же с правами администратора и дождаться. None — права не подтвердили.
pub(crate) fn run_elevated(args: &str) -> Option<u32> {
    // SAFETY: SHELLEXECUTEINFOW — структура из чисел и указателей, нулевые байты для неё допустимы.
    // Строки file, verb и params — наши, с нулём на конце, живут до конца функции, а Windows читает
    // их только во время вызова (SEE_MASK_NOASYNC). Описатель процесса hProcess Windows отдаёт нам
    // (SEE_MASK_NOCLOSEPROCESS): ждём его, читаем код выхода и закрываем ровно один раз.
    // GetLastError спрашиваем сразу после вызова, пока код ошибки ничем не затёрт. COM в этом потоке
    // остаётся включённым до конца процесса — он короткий (установщик или помощник обновления).
    unsafe {
        // Как советует документация ShellExecuteEx: COM в потоке и SEE_MASK_NOASYNC — чтобы вызов
        // гарантированно дождался ответа на запрос UAC (помощник обновления — процесс без окон).
        let _ = windows_sys::Win32::System::Com::CoInitializeEx(
            std::ptr::null(),
            (windows_sys::Win32::System::Com::COINIT_APARTMENTTHREADED | windows_sys::Win32::System::Com::COINIT_DISABLE_OLE1DDE) as u32,
        );
        let exe = std::env::current_exe().ok()?;
        let file = wide(&exe.to_string_lossy());
        let (verb, params) = (wide("runas"), wide(args));
        let mut si: SHELLEXECUTEINFOW = std::mem::zeroed();
        si.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        si.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        si.lpVerb = verb.as_ptr();
        si.lpFile = file.as_ptr();
        si.lpParameters = params.as_ptr();
        si.nShow = SW_SHOWNORMAL;
        log(&format!("права администратора: запрашиваю ({args})"));
        let t0 = std::time::Instant::now();
        let ok = ShellExecuteExW(&mut si);
        let err = GetLastError();
        log(&format!(
            "права администратора: ответ Windows через {} мс — {}, процесс {}",
            t0.elapsed().as_millis(),
            if ok != 0 {
                "успех".to_string()
            } else {
                format!("ошибка {err}")
            },
            if si.hProcess.is_null() { "нет" } else { "есть" }
        ));
        if ok == 0 {
            if err != ERROR_CANCELLED {
                log(&format!("запуск с правами администратора не удался: код {err}"));
            }
            return None;
        }
        if si.hProcess.is_null() {
            log("запуск с правами администратора: Windows не вернула процесс");
            return None;
        }
        windows_sys::Win32::System::Threading::WaitForSingleObject(si.hProcess, u32::MAX);
        let mut code = 1u32;
        windows_sys::Win32::System::Threading::GetExitCodeProcess(si.hProcess, &mut code);
        CloseHandle(si.hProcess);
        log(&format!("права администратора: процесс завершился с кодом {code}"));
        Some(code)
    }
}

/// Закрыть запущенную Hora (на время установки или удаления) и дождаться её выхода.
///
/// Сначала — по-хорошему: главному окну шлём WM_CLOSE (то же, что «Выход» в меню) и ждём до 5 секунд;
/// столько же сама Windows ждёт зависшую программу. Только если она так и не вышла (зависла),
/// завершаем принудительно — иначе её занятый файл не заменить. Настройки при этом не портятся:
/// config.ini и чёрный список программа пишет во временный файл и переименовывает, так что на
/// диске всегда лежит целый файл — прежний или новый.
fn close_running() {
    use windows_sys::Win32::System::Threading::*;
    // SAFETY: имя класса окна — наша строка с нулём на конце. h — окно, которое только что нашла
    // Windows; если оно успеет закрыться само, вызовы с ним просто вернут ошибку. Процесс открываем
    // ДО отправки WM_CLOSE, поэтому ph — точно та программа, а не новая с тем же номером; закрываем
    // ph один раз. pid — наша переменная на стеке.
    unsafe {
        let h = FindWindowW(wide("WallClockMain").as_ptr(), std::ptr::null());
        if h.is_null() {
            return;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, &mut pid);
        if pid == GetCurrentProcessId() {
            return;
        }
        let ph = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid);
        PostMessageW(h, WM_CLOSE, 0, 0);
        if !ph.is_null() {
            if WaitForSingleObject(ph, 5000) != WAIT_OBJECT_0 {
                TerminateProcess(ph, 0);
            }
            CloseHandle(ph);
        }
        // процесс живых обоев закроется сам, когда оборвётся канал
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
}

fn make_shortcut(lnk: &Path, exe: &Path, dir: &Path) -> windows::core::Result<()> {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    // SAFETY: обычные вызовы COM через обёртки крейта windows: объекты link и file сами считают
    // ссылки и освобождаются при выходе из блока, строки HSTRING живут до конца каждого вызова.
    // COM включаем в этом же потоке (повторное включение безвредно) и не выключаем: процесс короткий.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe.as_os_str()))?;
        link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        link.SetDescription(&HSTRING::from(tr("Обои, часы и погода на рабочем столе")))?;
        link.SetIconLocation(&HSTRING::from(exe.as_os_str()), 0)?;
        let file: IPersistFile = link.cast()?;
        file.Save(&HSTRING::from(lnk.as_os_str()), true)?;
    }
    Ok(())
}

fn root(all: bool) -> HKEY {
    if all {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    }
}

/// Команда удаления для «Параметры → Приложения»; тихая (quiet) — для winget и администраторов.
/// Путь в кавычках: в нём почти всегда есть пробел («Program Files»).
fn uninstall_command(exe: &str, quiet: bool) -> String {
    if quiet {
        format!("\"{exe}\" --uninstall --silent")
    } else {
        format!("\"{exe}\" --uninstall")
    }
}

/// Значение для реестра: строка или число.
#[derive(Debug, PartialEq)]
enum RegValue {
    Text(String),
    Number(u32),
}

/// Всё, что записывается о программе в список установленных: имя значения и само значение.
/// size_kb — размер программы в килобайтах (его показывают «Параметры → Приложения»).
fn uninstall_values(exe: &Path, dir: &Path, size_kb: u32) -> Vec<(&'static str, RegValue)> {
    use RegValue::{Number, Text};
    let exe_s = exe.display().to_string();
    vec![
        ("DisplayName", Text("Hora".into())),
        ("DisplayVersion", Text(env!("CARGO_PKG_VERSION").into())),
        ("Publisher", Text("Hora".into())),
        ("DisplayIcon", Text(format!("{exe_s},0"))),
        ("InstallLocation", Text(dir.display().to_string())),
        ("UninstallString", Text(uninstall_command(&exe_s, false))),
        ("QuietUninstallString", Text(uninstall_command(&exe_s, true))),
        ("NoModify", Number(1)),
        ("NoRepair", Number(1)),
        ("EstimatedSize", Number(size_kb)),
    ]
}

/// Записать значения через set (он возвращает код ошибки Windows, 0 — успех).
/// После неудачи остальные значения всё равно пробуем записать — пусть запись о программе будет
/// как можно полнее, — а возвращаем первую ошибку: имя значения и код.
fn write_values(values: &[(&'static str, RegValue)], mut set: impl FnMut(&str, &RegValue) -> u32) -> Result<(), (&'static str, u32)> {
    let mut first = None;
    for (name, value) in values {
        let code = set(name, value);
        if code != 0 && first.is_none() {
            first = Some((*name, code));
        }
    }
    first.map_or(Ok(()), Err)
}

/// Запись о программе в «Параметры → Приложения». Ошибка — если не открылся ключ реестра или
/// не записалось хотя бы одно значение: без них программу было бы не удалить обычным способом.
pub(crate) fn register_uninstall(all: bool, exe: &Path, dir: &Path) -> Result<(), String> {
    let size_kb = std::fs::metadata(exe).map(|m| (m.len() / 1024) as u32).unwrap_or(0);
    let values = uninstall_values(exe, dir, size_kb);
    let path = wide(UNINSTALL_KEY);
    let mut key: HKEY = std::ptr::null_mut();
    let (none, no_out) = (std::ptr::null(), std::ptr::null_mut());
    // SAFETY: корневой ключ — постоянный (HKLM или HKCU), path — наша строка с нулём на конце,
    // key — наша переменная: Windows запишет в неё открытый ключ только при успехе (r == 0).
    let r = unsafe { RegCreateKeyExW(root(all), path.as_ptr(), 0, none, 0, KEY_WRITE, std::ptr::null(), &mut key, no_out) };
    if r != 0 {
        return Err(if crate::i18n::en() {
            format!("code {r}")
        } else {
            format!("код {r}")
        });
    }
    let written = write_values(&values, |name, value| {
        let name = wide(name);
        // SAFETY: key открыт выше и ещё не закрыт. Имя и данные — наши буферы, они живут до конца
        // вызова; длина данных названа в байтах и равна настоящей (строка — вместе с нулём на конце).
        unsafe {
            match value {
                RegValue::Text(s) => {
                    let v = wide(s);
                    RegSetValueExW(key, name.as_ptr(), 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32)
                }
                RegValue::Number(n) => RegSetValueExW(key, name.as_ptr(), 0, REG_DWORD, n as *const u32 as *const u8, 4),
            }
        }
    });
    // ключ закрываем в любом случае — и после неудачной записи тоже
    // SAFETY: key открыт выше и закрывается ровно один раз; дальше он не используется
    unsafe { RegCloseKey(key) };
    written.map_err(|(name, code)| {
        if crate::i18n::en() {
            format!("code {code} ({name})")
        } else {
            format!("код {code} ({name})")
        }
    })
}

// ---------------- удаление ----------------

/// Hora.exe --uninstall (запускается из «Параметры → Приложения»).
pub fn uninstall() {
    let Some(exe) = std::env::current_exe().ok() else { return };
    let Some(dir) = exe.parent().map(|p| p.to_path_buf()) else { return };
    // удаляем только то, что ставил установщик: папку Hora в «Program Files» или в «Programs» профиля
    let all = install_dir(true).map(|d| same_path(&d, &dir)).unwrap_or(false);
    let mine = install_dir(false).map(|d| same_path(&d, &dir)).unwrap_or(false);
    if !all && !mine {
        message(
            TITLE_UNINSTALL,
            tr("Это переносная версия Hora"),
            tr("Её не нужно удалять через «Приложения» — просто удалите папку с программой."),
        );
        return;
    }
    let (b, wipe) = if silent() {
        (IDYES, false) // тихо: без вопросов, личные настройки не трогаем
    } else {
        dialog(&Dialog {
            title: TITLE_UNINSTALL,
            main: tr("Удалить Hora?"),
            content: tr("Будут удалены программа, ярлык в меню «Пуск» и автозапуск."),
            links: &[],
            common: windows_sys::Win32::UI::Controls::TDCBF_YES_BUTTON | windows_sys::Win32::UI::Controls::TDCBF_NO_BUTTON,
            check: Some((tr("Удалить также мои настройки, избранное и скачанные обои"), false)),
            shield: false,
        })
    };
    if b != IDYES {
        return;
    }
    // SAFETY: имя класса окна — наша строка с нулём на конце, живёт до конца вызова; заголовок не задан.
    let was_running = unsafe { !FindWindowW(wide("WallClockMain").as_ptr(), std::ptr::null()).is_null() };
    close_running();
    // Сами убираем системные части и папку, если прав хватает: установка «для себя» либо мы уже
    // запущены с правами администратора (выключенный UAC, winget от администратора).
    let direct = !all || crate::util::elevated();
    // Сначала — то, в чём могут отказать (права администратора), и только потом — личное. В обратном
    // порядке отказ в окне UAC оставлял программу «наполовину удалённой»: автозапуск уже снят,
    // настройки и избранное уже стёрты безвозвратно, а сама программа на месте.
    let elevated = if direct {
        None
    } else {
        // ярлык для всех, запись в HKLM и папка в Program Files — только с правами администратора;
        // помощник с правами сам удалит и папку (см. uninstall_system)
        Some(run_elevated(if silent() {
            "--uninstall-system --silent"
        } else {
            "--uninstall-system"
        }))
    };
    if !may_remove_personal(direct, elevated.flatten()) {
        // программу мы закрыли сами — возвращаем её, раз удаление не состоялось
        if was_running {
            let _ = std::process::Command::new(dir.join("Hora.exe")).current_dir(&dir).spawn();
        }
        message(
            TITLE_UNINSTALL,
            tr("Hora не удалена"),
            tr("Без прав администратора программу «для всех пользователей» удалить нельзя."),
        );
        return;
    }
    // личное — здесь, в процессе самого пользователя (права администратора может подтвердить
    // другая учётная запись, и тогда её HKCU и её папка данных были бы не теми)
    // автозапуск убираем, только если он ведёт в удаляемую папку (рядом может жить переносная копия)
    for name in ["Hora", "WallClock"] {
        if run_target(name).map(|p| inside_dir(&p, &dir)).unwrap_or(false) {
            // SAFETY: ключ — постоянный HKEY_CURRENT_USER; путь и имя значения — наши строки с нулём
            // на конце, они живут до конца этой строки кода, то есть дольше вызова
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide(name).as_ptr()) };
        }
    }
    if wipe {
        if let Some(data) = known_folder(&FOLDERID_LocalAppData).map(|p| p.join("Hora")) {
            let _ = std::fs::remove_dir_all(data);
        }
    }
    if direct {
        remove_system_parts(all, &dir);
    }
    message(TITLE_UNINSTALL, tr("Hora удалена"), tr("Спасибо, что пользовались!"));
    if direct {
        // Раньше здесь стояло «если не для всех» — и при удалении, уже запущенном с правами
        // администратора, папка в Program Files оставалась на диске.
        delete_dir_later(&dir); // уже после последнего окна: сразу выходим, папка освобождается
    }
}

/// Можно ли трогать личное (автозапуск, настройки, избранное) при удалении? Да, если системную
/// часть убираем сами (direct) либо помощник с правами администратора отчитался об успехе (код 0).
/// Отказ в правах (None) или ошибка помощника — личное остаётся нетронутым.
fn may_remove_personal(direct: bool, elevated: Option<u32>) -> bool {
    direct || elevated == Some(0)
}

/// Hora.exe --uninstall-system (с правами администратора): системная часть удаления «для всех».
pub fn uninstall_system() -> i32 {
    let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) else {
        return 1;
    };
    // только настоящая папка установки «для всех» и только с правами администратора
    if !install_dir(true).map(|d| same_path(&d, &dir)).unwrap_or(false) || !crate::util::elevated() {
        return 1;
    }
    remove_system_parts(true, &dir);
    delete_dir_later(&dir);
    0
}

/// Запись в «Приложениях» и ярлык в «Пуске».
fn remove_system_parts(all: bool, _dir: &Path) {
    // SAFETY: корневой ключ — постоянный (HKLM или HKCU), путь — наша строка с нулём на конце,
    // она живёт до конца вызова
    unsafe {
        RegDeleteKeyW(root(all), wide(UNINSTALL_KEY).as_ptr());
    }
    if let Some(lnk) = shortcut_path(all) {
        let _ = std::fs::remove_file(lnk);
    }
}

/// Удалить папку программы, когда она освободится: командная строка по ПОЛНЫМ путям из System32
/// (не из текущей папки — туда может подложить файл кто угодно), путь передаётся через переменную
/// окружения (без подстановки %…% из самого пути), до минуты повторов, пока exe ещё занят.
/// Где System32 — спрашиваем у Windows, а не берём из переменной SystemRoot: эта функция работает
/// и с правами администратора, а переменную мог подменить обычный пользователь.
fn delete_dir_later(dir: &Path) {
    let Some(sys) = crate::util::system_dir() else { return };
    let _ = delete_command(&sys, dir).spawn();
}

/// Текст команды для cmd.exe: до 60 раз пробовать удалить папку из переменной HORA_DIR, между
/// попытками — пауза (ping самому себе ждёт около секунды). Пути папки в самом тексте нет:
/// его подставит cmd из переменной окружения, уже внутрь кавычек.
fn delete_script(ping: &Path) -> String {
    format!(
        "/d /c for /l %i in (1,1,60) do @if exist \"%HORA_DIR%\" (rmdir /s /q \"%HORA_DIR%\" 2>nul & if exist \"%HORA_DIR%\" \"{}\" -n 2 127.0.0.1 >nul)",
        ping.display()
    )
}

/// Готовая (ещё не запущенная) команда удаления папки dir; sys — папка System32.
fn delete_command(sys: &Path, dir: &Path) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new(sys.join("cmd.exe"));
    c.raw_arg(delete_script(&sys.join("PING.EXE")))
        .env("HORA_DIR", dir)
        .current_dir(sys)
        .creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    c
}

/// Куда ведёт запись автозапуска (путь к exe без кавычек).
pub(crate) fn run_target(name: &str) -> Option<PathBuf> {
    let (key, name) = (wide(RUN_KEY), wide(name));
    let (flags, none) = (RRF_RT_REG_SZ, std::ptr::null_mut());
    // SAFETY: key и name — наши строки с нулём на конце. Первый вызов только спрашивает размер
    // значения в байтах (буфер не задан). Во втором передаём свой буфер не меньше этого размера
    // (size / 2 + 1 чисел по два байта) и сам размер в size — больше Windows не запишет; если
    // значение за это время выросло, вернётся ошибка, а не запись за край буфера.
    unsafe {
        let mut size: u32 = 0;
        if RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            flags,
            none,
            std::ptr::null_mut(),
            &mut size,
        ) != 0
            || size == 0
        {
            return None;
        }
        let mut buf = vec![0u16; size as usize / 2 + 1];
        if RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            flags,
            none,
            buf.as_mut_ptr() as *mut _,
            &mut size,
        ) != 0
        {
            return None;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(run_value_exe(&String::from_utf16_lossy(&buf[..n])))
    }
}

/// Путь к программе из строки автозапуска. В реестре лежит командная строка: путь в кавычках и,
/// возможно, параметры после них. Без кавычек берём строку целиком: в пути бывают пробелы
/// («Program Files»), и угадывать, где он кончился, нельзя.
fn run_value_exe(value: &str) -> PathBuf {
    let v = value.trim();
    let exe = match v.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(rest),
        None => v.trim_end_matches('"'),
    };
    PathBuf::from(exe.trim())
}

/// Файл лежит в этой папке (или глубже)? Как и same_path — без учёта регистра букв: для Windows
/// «C:\Programs\Hora» и «c:\programs\hora» — одна папка, а в автозапуске путь мог быть записан
/// как угодно. Сравниваем по частям пути, поэтому «Hora2» не считается папкой «Hora».
fn inside_dir(file: &Path, dir: &Path) -> bool {
    let part = |c: std::path::Component| c.as_os_str().to_string_lossy().to_lowercase();
    let mut rest = file.components();
    let mut any = false;
    for d in dir.components() {
        any = true;
        if rest.next().map(part) != Some(part(d)) {
            return false;
        }
    }
    any // пустая «папка» ничего не содержит
}

/// Один и тот же путь? Без учёта регистра букв и обратной черты на конце.
pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase();
    norm(a) == norm(b)
}

// Тесты лежат отдельно — в src/setup/tests.rs.
#[cfg(test)]
mod tests;
