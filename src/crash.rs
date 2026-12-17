// Падения программы.
//
// Если Hora упала (ошибка в коде Rust — «паника» — или сбой уровня системы, например обращение
// к чужой памяти), то:
//   1) причина записывается в crash.txt рядом с настройками (версия, Windows, где упала);
//   2) главная программа один раз перезапускается сама (чтобы часы и обои не пропали с экрана),
//      но не чаще раза в 2 минуты — иначе падение по кругу съело бы процессор;
//   3) при следующем запуске значок в трее предлагает сообщить об ошибке: щелчок открывает
//      на GitHub готовую форму с текстом отчёта. Само ничего не отправляется — человек видит
//      текст и сам решает, нажимать ли «Submit».

use crate::util::{app_dir, url_encode_raw, wide};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

static RESTART: AtomicBool = AtomicBool::new(false);
static ROLE_LIVE: AtomicBool = AtomicBool::new(false);
static FIRED: AtomicBool = AtomicBool::new(false);

const ISSUES: &str = "https://github.com/dark-knight-soul/hora/issues/new";

/// Самая длинная ссылка, которую мы собираем, — в байтах уже готового (закодированного) адреса.
/// Ссылку такой длины открывают и сама Windows, и любой браузер (у старых программ предел — 2083).
/// Считать нужно именно готовый адрес: при кодировании русская буква занимает 6 байт, значок — 12,
/// и «1500 символов отчёта» легко превращались в ссылку на 9–18 тысяч байт. Отчёт целиком всё равно
/// лежит в crash.txt — в ссылку попадает его начало (причина и место сбоя).
const URL_MAX_BYTES: usize = 2000;

fn report_path() -> PathBuf {
    app_dir().join("crash.txt")
}

/// Метка «о падении ещё не сообщали» (её снимает следующий запуск).
fn marker_path() -> PathBuf {
    app_dir().join("crash.new")
}

/// Включить перехват падений. restart — перезапускать ли программу (главный процесс — да;
/// процесс живых обоев — нет, его и так перезапустит главная программа).
pub fn install(restart: bool) {
    RESTART.store(restart, Ordering::Relaxed);
    ROLE_LIVE.store(!restart, Ordering::Relaxed);
    std::panic::set_hook(Box::new(|info| {
        let p = info.payload();
        let msg = p
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| p.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "?".into());
        let place = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let thread = std::thread::current().name().unwrap_or("?").to_string();
        handle(&format!("panic: {msg}\nwhere: {place}\nthread: {thread}"));
    }));
    // SAFETY: on_exception — обычная функция программы с тем видом вызова, которого ждёт Windows;
    // она существует всё время работы процесса, так что сохранённый системой указатель не устареет.
    unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter(Some(on_exception));
    }
}

/// Сбой уровня системы (исключение, которое никто не обработал).
///
/// Работает в уже сломанном процессе и при этом выделяет память (format!, строки) — см. пояснение
/// о принятом риске у `handle`.
// SAFETY: функцию вызывает только Windows (мы отдали её в SetUnhandledExceptionFilter) — в потоке,
// где случился сбой, когда ни один обработчик исключение не взял. Структуры по указателям `ep`
// и `ExceptionRecord` заполняет система, они живы всё время вызова и отсюда только читаются;
// оба указателя проверяем на null. Массив ExceptionInformation читаем в его границах: индексы
// 0 и 1 — только когда система сама сообщила, что параметров не меньше двух.
unsafe extern "system" fn on_exception(ep: *const windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS) -> i32 {
    if !ep.is_null() && !(*ep).ExceptionRecord.is_null() {
        let rec = &*(*ep).ExceptionRecord;
        let addr = rec.ExceptionAddress as usize;
        let mut text = format!("exception: 0x{:08X}\nat: {}", rec.ExceptionCode as u32, module_offset(addr));
        // обращение к чужой памяти: что делали (чтение/запись) и по какому адресу
        if rec.ExceptionCode as u32 == 0xC000_0005 && rec.NumberParameters >= 2 {
            let kind = match rec.ExceptionInformation[0] {
                0 => "read",
                1 => "write",
                8 => "execute",
                _ => "?",
            };
            text += &format!("\naccess: {kind} 0x{:X}", rec.ExceptionInformation[1]);
        }
        text += &stack_in_hora();
        handle(&text);
    }
    1 // EXCEPTION_EXECUTE_HANDLER — завершить процесс
}

/// Несколько адресов возврата внутри самой Hora — по ним видно, из какого места кода
/// был вызов, который упал внутри системной библиотеки.
fn stack_in_hora() -> String {
    use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    let mut frames = [std::ptr::null_mut::<std::ffi::c_void>(); 48];
    // SAFETY: frames — наш массив, его настоящая длина передана рядом: система запишет не больше
    // стольких адресов и вернёт, сколько записала. Адреса дальше нужны только как числа.
    let n = unsafe { RtlCaptureStackBackTrace(0, frames.len() as u32, frames.as_mut_ptr(), std::ptr::null_mut()) } as usize;
    // SAFETY: с null функция отдаёт адрес загрузки самого exe; ничего по указателям не читает.
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    if base == 0 {
        return String::new();
    }
    // размер образа exe — из заголовка PE (SizeOfImage)
    // SAFETY: base — начало образа exe в памяти; его заголовки загружены и доступны на чтение, пока
    // жив процесс. По смещению 0x3C лежит смещение заголовка PE, а поле SizeOfImage находится
    // на 24 + 56 байт дальше — одинаково для 32- и 64-битных программ. Читаем через read_unaligned,
    // чтобы не зависеть от выравнивания адреса.
    let size = unsafe {
        let pe = base + ((base + 0x3C) as *const u32).read_unaligned() as usize;
        ((pe + 24 + 56) as *const u32).read_unaligned() as usize
    };
    let in_hora = |a: &usize| *a >= base && *a < base + size;
    let ours: Vec<String> = frames[..n.min(frames.len())]
        .iter()
        .map(|f| *f as usize)
        .filter(in_hora)
        .take(10)
        .map(|a| format!("0x{:X}", a - base))
        .collect();
    if ours.is_empty() {
        String::new()
    } else {
        format!("\nstack (Hora.exe+): {}", ours.join(" "))
    }
}

/// «Hora.exe+0x1A2B3» — по смещению внутри модуля место находится в той же сборке.
fn module_offset(addr: usize) -> String {
    use windows_sys::Win32::System::LibraryLoader::*;
    // SAFETY: с флагом FROM_ADDRESS второй параметр — просто адрес для поиска модуля, по нему
    // ничего не читают; UNCHANGED_REFCOUNT — счётчик модуля не трогаем, поэтому и освобождать
    // нечего. m и buf — локальные, длина буфера передана верная; система возвращает, сколько
    // символов записала (не больше длины буфера).
    unsafe {
        let mut m: windows_sys::Win32::Foundation::HMODULE = std::ptr::null_mut();
        let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        if GetModuleHandleExW(flags, addr as *const u16, &mut m) == 0 || m.is_null() {
            return format!("0x{addr:X}");
        }
        let mut buf = [0u16; 260];
        let n = (GetModuleFileNameW(m, buf.as_mut_ptr(), buf.len() as u32) as usize).min(buf.len());
        let path = String::from_utf16_lossy(&buf[..n]);
        // только имя файла — без папок (в них может быть имя пользователя)
        let name = path.rsplit(['\\', '/']).next().unwrap_or("?").to_string();
        format!("{name}+0x{:X}", addr.wrapping_sub(m as usize))
    }
}

/// Записать отчёт о падении и, если нужно, перезапустить программу.
///
/// Честно о риске. Функция работает в уже сломанном процессе — из обработчика паники или из
/// фильтра необработанных исключений (`on_exception`) — и при этом выделяет память (format!,
/// строки, пути), читает реестр, пишет файлы и запускает новый процесс. Если сбой вызван
/// испорченной кучей или поток упал прямо внутри выделения памяти (держа замок кучи), то новое
/// выделение здесь может упасть ещё раз или зависнуть; при переполнении стека на отчёт может
/// не хватить самого стека. Тогда отчёта и перезапуска не будет, а в худшем случае процесс
/// повиснет, пока его не снимут вручную.
///
/// Риск принят сознательно: такие сбои редки рядом с обычными (паника, null-указатель, ошибка
/// в вызове Windows или в драйвере видеокарты), а без отчёта о падениях мы не узнавали бы вовсе.
/// Запись совсем без выделения памяти (заранее заготовленный буфер и прямой WriteFile) — это
/// переделка всего обработчика, отдельная задача.
fn handle(details: &str) {
    // второе падение во время записи первого — не повторяемся
    if FIRED.swap(true, Ordering::SeqCst) {
        return;
    }
    // журнал (util::log) здесь не трогаем: он под замком, а упасть могли как раз внутри него
    let prev = std::fs::metadata(report_path()).and_then(|m| m.modified()).ok();
    // SAFETY: SYSTEMTIME — восемь чисел u16, нули для неё — допустимое значение.
    let mut st = unsafe { std::mem::zeroed() };
    // SAFETY: передаём указатель на свою локальную структуру; Windows заполняет её целиком
    // прямо во время вызова и указатель у себя не оставляет.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st) };
    let role = if ROLE_LIVE.load(Ordering::Relaxed) {
        "live wallpaper process"
    } else {
        "main"
    };
    let text = format!(
        "Hora {} ({role})\ntime: {:04}-{:02}-{:02} {:02}:{:02}:{:02}\nwindows: {}\n{}\n",
        env!("CARGO_PKG_VERSION"),
        st.wYear,
        st.wMonth,
        st.wDay,
        st.wHour,
        st.wMinute,
        st.wSecond,
        windows_version(),
        sanitize(details)
    );
    let _ = std::fs::write(report_path(), &text);
    let _ = std::fs::write(marker_path(), "");
    let recent = prev.and_then(|t| t.elapsed().ok()).map(|d| d.as_secs() < 120).unwrap_or(false);
    if RESTART.load(Ordering::Relaxed) && !recent {
        if let Ok(exe) = std::env::current_exe() {
            let mut cmd = std::process::Command::new(&exe);
            cmd.arg("--after-crash").arg(std::process::id().to_string());
            if let Some(dir) = exe.parent() {
                cmd.current_dir(dir);
            }
            let _ = cmd.spawn();
        }
    }
}

/// Убрать из текста папку профиля (там имя пользователя Windows).
fn sanitize(s: &str) -> String {
    match std::env::var_os("USERPROFILE") {
        Some(home) => hide_home(s, &home.to_string_lossy()),
        None => s.to_string(),
    }
}

/// Заменяет в тексте домашнюю папку `home` на «%USERPROFILE%» — в любой записи пути:
/// с обратными слэшами, с прямыми и с удвоенными (так пути выглядят в отладочном выводе Rust).
/// Регистр букв не важен: Windows его в путях не различает, и один и тот же профиль встречается
/// как «C:\Users\Ivan» и как «c:\users\ivan» — имя пользователя не должно утечь ни в каком виде.
fn hide_home(s: &str, home: &str) -> String {
    // слишком короткий путь («C:\») заменять нельзя: он встретится в начале любого пути
    if home.len() <= 3 {
        return s.to_string();
    }
    let plain = replace_ignore_case(s, home, "%USERPROFILE%");
    let forward = replace_ignore_case(&plain, &home.replace('\\', "/"), "%USERPROFILE%");
    replace_ignore_case(&forward, &home.replace('\\', "\\\\"), "%USERPROFILE%")
}

/// Заменяет все вхождения `needle` в `text` на `with`, не различая большие и маленькие буквы
/// (в том числе русские).
fn replace_ignore_case(text: &str, needle: &str, with: &str) -> String {
    if needle.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        // совпало — пропускаем найденное целиком, нет — переносим один знак и пробуем со следующего
        let skip = match match_len_ignore_case(rest, needle) {
            Some(len) => {
                out.push_str(with);
                len
            }
            None => {
                out.push(c);
                c.len_utf8()
            }
        };
        rest = rest.get(skip..).unwrap_or("");
    }
    out
}

/// Если `text` начинается с `needle` (без учёта регистра) — сколько байт `text` занимает совпадение.
/// Длина считается по самому тексту: у больших и маленьких букв она бывает разной.
fn match_len_ignore_case(text: &str, needle: &str) -> Option<usize> {
    let mut chars = text.char_indices();
    for n in needle.chars() {
        let (_, c) = chars.next()?;
        if c != n && !c.to_lowercase().eq(n.to_lowercase()) {
            return None;
        }
    }
    Some(chars.next().map_or(text.len(), |(i, _)| i))
}

/// «Windows 11 25H2 (26200.7171)» — из реестра.
pub fn windows_version() -> String {
    use windows_sys::Win32::System::Registry::*;
    const KEY: &str = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";
    let key = wide(KEY);
    let get_str = |name: &str| -> Option<String> {
        let name = wide(name);
        let mut buf = [0u16; 64];
        let mut size = (buf.len() * 2) as u32;
        let out = buf.as_mut_ptr() as *mut std::ffi::c_void;
        // SAFETY: key и name — живые строки UTF-16 с нулём в конце; out смотрит на локальный буфер
        // buf, его размер в байтах передан в size, больше система не запишет; для типа REG_SZ она
        // сама ставит ноль в конце строки.
        let r = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                out,
                &mut size,
            )
        };
        if r != 0 {
            return None;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]))
    };
    let ubr_name = wide("UBR");
    let mut ubr = 0u32;
    let mut size = 4u32;
    let out = &mut ubr as *mut u32 as *mut std::ffi::c_void;
    // SAFETY: строки живые и с нулём в конце; out смотрит на локальное число ubr в 4 байта, ровно
    // этот размер передан в size, а тип ограничен REG_DWORD. Если значения нет, ubr остаётся нулём.
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            ubr_name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            out,
            &mut size,
        )
    };
    let build = get_str("CurrentBuild").unwrap_or_default();
    // в реестре Windows 11 до сих пор пишет «Windows 10» — различаем по номеру сборки
    let name = if build.parse::<u32>().unwrap_or(0) >= 22000 {
        "Windows 11"
    } else {
        "Windows 10"
    };
    let disp = get_str("DisplayVersion").unwrap_or_default();
    format!("{name} {disp} ({build}.{ubr})").replace("  ", " ")
}

/// Перезапуск после падения: дождаться, пока упавший процесс завершится (иначе он ещё держит
/// защиту «только одна копия программы»).
pub fn wait_for(pid: u32) {
    use windows_sys::Win32::System::Threading::*;
    // SAFETY: процесс открываем только с правом «ждать завершения»; хэндл проверяем на null,
    // используем только здесь и закрываем ровно один раз. Если процесса с таким номером
    // уже нет, OpenProcess вернёт null и ждать нечего.
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            WaitForSingleObject(h, 10_000);
            windows_sys::Win32::Foundation::CloseHandle(h);
        }
    }
}

/// Было ли падение, о котором ещё не сообщили (метку снимаем: предлагаем один раз).
pub fn take_new() -> bool {
    let p = marker_path();
    if p.exists() {
        let _ = std::fs::remove_file(p);
        report_path().exists()
    } else {
        false
    }
}

/// Ссылка на форму «Ошибка» на GitHub с уже заполненными полями (версия, Windows, отчёт о падении).
pub fn issue_url() -> String {
    let report = std::fs::read_to_string(report_path()).unwrap_or_default();
    build_issue_url(env!("CARGO_PKG_VERSION"), &windows_version(), &sanitize(&report), crate::i18n::en())
}

/// Собирает ссылку из готовых частей (файлы и реестр не трогает). `report` — уже очищенный
/// от имени пользователя текст отчёта; пустой — значит падения не было, и поля про него не нужны.
/// Готовая ссылка не длиннее URL_MAX_BYTES: отчёту достаётся место, оставшееся после остальных полей.
fn build_issue_url(version: &str, windows: &str, report: &str, en: bool) -> String {
    let mut url = format!(
        "{ISSUES}?template=bug_report.yml&version={}&windows={}",
        url_encode_raw(version),
        url_encode_raw(windows)
    );
    if !report.is_empty() {
        let title = if en {
            "Hora crashed"
        } else {
            "Hora закрылась с ошибкой"
        };
        let what = if en {
            "Hora closed unexpectedly. What I was doing at that moment: "
        } else {
            "Hora неожиданно закрылась. Что я делал в этот момент: "
        };
        url += &format!("&title={}&what={}&log=", url_encode_raw(title), url_encode_raw(what));
        let room = URL_MAX_BYTES.saturating_sub(url.len());
        url += &encode_within(report, room);
    }
    url
}

/// Кодирует для адреса начало `text` — столько, сколько помещается в `max` байт готового адреса.
/// Режет только между знаками исходного текста: ни «%XX» посередине, ни половины русской буквы
/// (она кодируется двумя тройками «%D1%91») в конце не остаётся — иначе получатель увидел бы мусор.
fn encode_within(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut utf8 = [0u8; 4];
    for c in text.chars() {
        let piece = url_encode_raw(c.encode_utf8(&mut utf8));
        if out.len() + piece.len() > max {
            break;
        }
        out += &piece;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = r"C:\Users\ivan.petrov";
    const BASE: &str = "https://github.com/dark-knight-soul/hora/issues/new?template=bug_report.yml";

    /// Значение поля `log` из ссылки (оно последнее).
    fn log_field(url: &str) -> &str {
        url.split("&log=").nth(1).expect("в ссылке нет поля log")
    }

    #[test]
    fn encoding() {
        assert_eq!(url_encode_raw("a b/ё"), "a%20b%2F%D1%91");
    }

    #[test]
    fn encoding_keeps_safe_chars() {
        assert_eq!(url_encode_raw("AZaz09-_.~"), "AZaz09-_.~");
        assert_eq!(url_encode_raw(""), "");
    }

    #[test]
    fn encoding_escapes_everything_else() {
        // знаки, которые сломали бы строку запроса или оборвали поле
        assert_eq!(url_encode_raw("a&b=c?d#e+f%g"), "a%26b%3Dc%3Fd%23e%2Bf%25g");
        assert_eq!(url_encode_raw("line1\r\nline2\t"), "line1%0D%0Aline2%09");
        assert_eq!(url_encode_raw(r#"C:\x "y""#), "C%3A%5Cx%20%22y%22");
        assert_eq!(url_encode_raw("(26200.7171)"), "%2826200.7171%29");
        // не-ASCII — по байтам UTF-8: два байта у кириллицы, четыре у значка
        assert_eq!(url_encode_raw("Привет"), "%D0%9F%D1%80%D0%B8%D0%B2%D0%B5%D1%82");
        assert_eq!(url_encode_raw("\u{1F327}"), "%F0%9F%8C%A7");
    }

    #[test]
    fn home_with_backslashes_is_hidden() {
        let text = r"panic: cannot open C:\Users\ivan.petrov\AppData\Local\Hora\config.ini";
        assert_eq!(
            hide_home(text, HOME),
            r"panic: cannot open %USERPROFILE%\AppData\Local\Hora\config.ini"
        );
    }

    #[test]
    fn home_with_forward_slashes_is_hidden() {
        let text = "where: C:/Users/ivan.petrov/.cargo/registry/src/x.rs:10";
        assert_eq!(hide_home(text, HOME), "where: %USERPROFILE%/.cargo/registry/src/x.rs:10");
    }

    #[test]
    fn home_with_doubled_backslashes_is_hidden() {
        // так путь выглядит, когда его напечатали через {:?}
        let text = format!("panic: {:?}", std::path::Path::new(r"C:\Users\ivan.petrov\Pictures\a.jpg"));
        assert!(text.contains(r"C:\\Users\\ivan.petrov"), "проверяем именно удвоенные слэши: {text}");
        assert_eq!(hide_home(&text, HOME), r#"panic: "%USERPROFILE%\\Pictures\\a.jpg""#);
    }

    #[test]
    fn home_is_hidden_everywhere() {
        let text = "a: C:\\Users\\ivan.petrov\\x\nb: C:/Users/ivan.petrov/y\nc: C:\\Users\\ivan.petrov";
        let out = hide_home(text, HOME);
        assert_eq!(out, "a: %USERPROFILE%\\x\nb: %USERPROFILE%/y\nc: %USERPROFILE%");
        assert!(!out.contains("ivan"));
    }

    #[test]
    fn home_with_cyrillic_name_is_hidden() {
        assert_eq!(
            hide_home(r"at C:\Users\Иван\file.txt", r"C:\Users\Иван"),
            r"at %USERPROFILE%\file.txt"
        );
    }

    // Windows не различает регистр в путях: профиль, записанный другими буквами, — тот же профиль,
    // и имя пользователя в отчёт попасть не должно ни в каком виде.
    #[test]
    fn home_in_another_letter_case_is_hidden() {
        let text = "a: c:\\users\\IVAN.PETROV\\x\nb: C:/USERS/Ivan.Petrov/y\nc: \"c:\\\\users\\\\ivan.PETROV\\\\z\"";
        let out = hide_home(text, HOME);
        assert_eq!(out, "a: %USERPROFILE%\\x\nb: %USERPROFILE%/y\nc: \"%USERPROFILE%\\\\z\"");
        assert!(!out.to_lowercase().contains("ivan"));
        // и наоборот: профиль в переменной записан маленькими буквами, в тексте — как на диске
        assert_eq!(
            hide_home(r"open C:\Users\Ivan.Petrov\a.jpg", r"c:\users\ivan.petrov"),
            r"open %USERPROFILE%\a.jpg"
        );
        // русское имя — тоже без учёта регистра
        assert_eq!(
            hide_home(r"at c:\users\ИВАН\file.txt and C:/Users/иван/b", r"C:\Users\Иван"),
            r"at %USERPROFILE%\file.txt and %USERPROFILE%/b"
        );
        // похожий, но другой путь не трогаем; остальной текст остаётся буква в букву
        let other = r"C:\Users\ivan.petrova\x, C:\Users\ivan, ΑΒΓ Straße İ";
        assert_eq!(hide_home(other, r"C:\Users\ivan.petrovich"), other);
    }

    #[test]
    fn replace_ignore_case_basics() {
        assert_eq!(replace_ignore_case("aXbxc", "x", "-"), "a-b-c");
        assert_eq!(replace_ignore_case("ПривеТ привет", "привет", "!"), "! !");
        assert_eq!(replace_ignore_case("aaa", "aa", "b"), "ba", "совпадения не перекрываются");
        assert_eq!(replace_ignore_case("abc", "", "-"), "abc", "пустой образец ничего не меняет");
        assert_eq!(replace_ignore_case("", "a", "-"), "");
        assert_eq!(replace_ignore_case("ab", "abc", "-"), "ab", "образец длиннее текста");
        // буквы разной длины в байтах (İ — два байта, i — один) текст не портят
        assert_eq!(replace_ignore_case("xİy😀z", "Y😀", "-"), "xİ-z");
    }

    #[test]
    fn text_without_home_is_untouched() {
        let text = r"exception: 0xC0000005 at: Hora.exe+0x1A2B3, C:\Windows\System32\d3d11.dll, C:\Users\Public\x";
        assert_eq!(hide_home(text, HOME), text);
        assert_eq!(hide_home("", HOME), "");
    }

    #[test]
    fn short_home_is_not_replaced() {
        let text = r"C:\Windows\System32\x.dll and C:/Windows and C: and \";
        // «C:\» или пустая строка вместо профиля: замена испортила бы все пути подряд
        for home in ["", "C:", r"C:\", "C:/", r"\"] {
            assert_eq!(hide_home(text, home), text, "home = {home:?}");
        }
        // четыре символа — уже папка, а не корень диска
        assert_eq!(hide_home(r"C:\U\x and C:/U/y", r"C:\U"), "%USERPROFILE%\\x and %USERPROFILE%/y");
    }

    #[test]
    fn sanitize_uses_real_profile() {
        // переменные окружения не меняем — только читаем то, что есть
        let Some(home) = std::env::var_os("USERPROFILE")
            .map(|h| h.to_string_lossy().to_string())
            .filter(|h| h.len() > 3)
        else {
            return;
        };
        assert_eq!(
            sanitize(&format!("open {home}\\Pictures\\a.jpg")),
            "open %USERPROFILE%\\Pictures\\a.jpg"
        );
        assert_eq!(sanitize("nothing personal here"), "nothing personal here");
    }

    #[test]
    fn url_has_fields() {
        // Собираем ссылку из настоящих версии программы и Windows, но без issue_url(): та читает
        // crash.txt из папки данных пользователя, а app_dir() ещё и создаёт эту папку — тестам
        // туда нельзя.
        let u = build_issue_url(env!("CARGO_PKG_VERSION"), &windows_version(), "", crate::i18n::en());
        assert!(u.starts_with("https://github.com/dark-knight-soul/hora/issues/new?template=bug_report.yml&version="));
        assert!(u.contains("&windows=Windows"));
    }

    #[test]
    fn url_without_report_has_only_version_and_windows() {
        let u = build_issue_url("0.8.0", "Windows 11 25H2 (26200.7171)", "", true);
        assert_eq!(u, format!("{BASE}&version=0.8.0&windows=Windows%2011%2025H2%20%2826200.7171%29"));
    }

    #[test]
    fn url_with_report_has_title_and_log() {
        let u = build_issue_url("0.8.0", "Windows 10 22H2 (19045.1)", "panic: boom\nwhere: src/main.rs:10\n", true);
        let start = format!("{BASE}&version=0.8.0&windows=Windows%2010%2022H2%20%2819045.1%29&title=Hora%20crashed&what=Hora%20closed");
        assert!(u.starts_with(&start), "{u}");
        assert_eq!(log_field(&u), "panic%3A%20boom%0Awhere%3A%20src%2Fmain.rs%3A10%0A");
        // в готовой ссылке не остаётся ничего, что браузер понял бы по-своему
        assert!(!u.contains(' ') && !u.contains('\n') && !u.contains('#'));
    }

    #[test]
    fn url_title_follows_language() {
        let en = build_issue_url("1.0.0", "Windows 11", "x", true);
        let ru = build_issue_url("1.0.0", "Windows 11", "x", false);
        assert!(en.contains("&title=Hora%20crashed&"));
        assert!(ru.contains(&format!("&title={}&", url_encode_raw("Hora закрылась с ошибкой"))));
        assert_ne!(en, ru);
        assert_eq!(log_field(&en), log_field(&ru));
    }

    /// Раскодирует поле ссылки обратно в текст. None — в поле остался обрывок: «%X» без второй цифры
    /// или половина многобайтовой буквы.
    fn decode_field(field: &str) -> Option<String> {
        let mut bytes = Vec::new();
        let mut rest = field.as_bytes();
        while let Some((&b, tail)) = rest.split_first() {
            if b == b'%' {
                let hex = std::str::from_utf8(tail.get(..2)?).ok()?;
                bytes.push(u8::from_str_radix(hex, 16).ok()?);
                rest = tail.get(2..)?;
            } else {
                bytes.push(b);
                rest = tail;
            }
        }
        String::from_utf8(bytes).ok()
    }

    #[test]
    fn short_report_goes_into_the_url_whole() {
        let report = "panic: boom\nwhere: src/main.rs:10\nthread: main\nпричина: «ё» 🌧\n";
        for en in [true, false] {
            let u = build_issue_url("0.8.0", "Windows 11 25H2 (26200.7171)", report, en);
            assert!(u.len() <= URL_MAX_BYTES);
            assert_eq!(decode_field(log_field(&u)).as_deref(), Some(report));
        }
    }

    // Предел — на длину готовой ссылки в байтах, какой бы текст ни был в отчёте: латиница (1 байт
    // на знак), знаки препинания (3), русские буквы (6), значки (12).
    #[test]
    fn url_never_exceeds_the_limit() {
        let mixed = "panic: не удалось открыть файл 🌧 C:\\x\\y.jpg\n".repeat(200);
        for (name, report) in [
            ("латиница", "x".repeat(5000)),
            ("знаки", " :/\n".repeat(2000)),
            ("русский", "ё".repeat(2000)),
            ("значки", "🌧".repeat(2000)),
            ("вперемешку", mixed),
        ] {
            for en in [true, false] {
                let u = build_issue_url("0.8.0", "Windows 11 25H2 (26200.7171)", &report, en);
                assert!(u.len() <= URL_MAX_BYTES, "{name}: ссылка {} байт", u.len());
                // место использовано почти целиком: до предела не хватило меньше одного знака (12 байт)
                assert!(u.len() > URL_MAX_BYTES - 12, "{name}: ссылка всего {} байт", u.len());
                // в ссылку попало начало отчёта, и обрезано оно между знаками, а не посреди «%XX»
                let log = decode_field(log_field(&u)).unwrap_or_else(|| panic!("{name}: в конце поля остался обрывок"));
                assert!(!log.is_empty() && report.starts_with(&log), "{name}");
            }
        }
    }

    #[test]
    fn url_report_is_cut_between_characters() {
        // русская буква — это «%D1%91»: в 13 байт помещаются две буквы, а не две с третью
        assert_eq!(encode_within("ёёёё", 13), "%D1%91%D1%91");
        assert_eq!(encode_within("ёёёё", 12), "%D1%91%D1%91");
        assert_eq!(encode_within("ёёёё", 11), "%D1%91");
        assert_eq!(encode_within("ёёёё", 5), "");
        // значок — четыре тройки: либо целиком, либо никак
        assert_eq!(encode_within("a🌧b", 12), "a");
        assert_eq!(encode_within("a🌧b", 13), "a%F0%9F%8C%A7");
        assert_eq!(encode_within("a🌧b", 14), "a%F0%9F%8C%A7b");
        // «%XX» не рвётся
        assert_eq!(encode_within("a b", 3), "a");
        assert_eq!(encode_within("a b", 4), "a%20");
        // хватает места — текст целиком, как у обычного кодирования
        assert_eq!(encode_within("a b/ё", 1000), url_encode_raw("a b/ё"));
        assert_eq!(encode_within("", 10), "");
        assert_eq!(encode_within("abc", 0), "");
    }

    #[test]
    fn url_length_does_not_depend_on_report_size() {
        // длиннее предела — обрезается, начало сохраняется
        let long = format!("HEAD{}", "y".repeat(5000));
        let a = build_issue_url("1", "W", &long, true);
        assert!(log_field(&a).starts_with("HEADyyy"));
        let b = build_issue_url("1", "W", &"y".repeat(100_000), true);
        assert_eq!((a.len(), b.len()), (URL_MAX_BYTES, URL_MAX_BYTES));
        // остальные поля от размера отчёта не зависят
        assert_eq!(a.split("&log=").next(), b.split("&log=").next());
        // даже если остальные поля сами заняли всё место, ссылка собирается (отчёту места не осталось)
        let u = build_issue_url("1", &"W".repeat(3000), "panic", true);
        assert_eq!(log_field(&u), "");
    }

    #[test]
    fn windows_version_looks_right() {
        let v = windows_version();
        assert!(!v.is_empty());
        assert!(v.starts_with("Windows 10 ") || v.starts_with("Windows 11 "), "{v}");
        // «Windows 11 25H2 (26200.7171)»: в конце — сборка в скобках
        assert!(v.contains('(') && v.ends_with(')'), "{v}");
        assert!(!v.contains("  "), "двойных пробелов быть не должно: {v}");
        // читается из реестра и от вызова к вызову не меняется
        assert_eq!(v, windows_version());
    }
}
