// Мелкие помощники: строки для WinAPI, тексты из файлов и для адресов, пути, случайные числа,
// посылки между потоками, журнал, сброс памяти.
use std::ffi::OsStr;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

// ---------------- строки ----------------

/// Строка → UTF-16 с нулём на конце (формат строк WinAPI).
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// То же для путей и имён файлов: в них бывают символы, которых нет в обычной строке Rust,
/// поэтому берём их как есть, без перекодирования.
pub fn wide_os(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Копирует строку в буфер фиксированной длины (для структур вроде NOTIFYICONDATA).
/// Что не поместилось — обрезается; в конце всегда стоит ноль.
pub fn copy_to_buf(dst: &mut [u16], s: &str) {
    // в пустой буфер не влезет даже завершающий ноль
    if dst.is_empty() {
        return;
    }
    let mut i = 0;
    for c in s.encode_utf16() {
        if i + 1 >= dst.len() {
            break;
        }
        dst[i] = c;
        i += 1;
    }
    // обрезка могла прийтись на середину пары (эмодзи в UTF-16 — два числа подряд):
    // одинокую первую половинку не оставляем, Windows показала бы вместо неё «квадратик»
    if i > 0 && (0xD800..0xDC00).contains(&dst[i - 1]) {
        i -= 1;
    }
    dst[i] = 0;
}

/// Текст из байтов файла: UTF-8 либо UTF-16LE с меткой FF FE в начале (так Блокнот сохраняет
/// «Юникод»). Сама метка (FF FE, у UTF-8 — EF BB BF) в текст не попадает. Битые места заменяются
/// знаком-заглушкой: файл, который правили руками, читаем как получится, а не отказываемся.
pub fn text_from_bytes(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        // лишний байт в конце (файл обрезан на полуслове) отбрасывается
        let w: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p)).collect();
        return String::from_utf16_lossy(&w);
    }
    let rest = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(rest).into_owned()
}

/// Текст для вставки в адрес (запрос к сайту): буквы, цифры и «-_.~» остаются как есть, всё
/// остальное (пробелы, кириллица, «&», «/»…) записывается как %XX по байтам UTF-8.
/// Пробелы по краям обрезаются.
pub fn url_encode(s: &str) -> String {
    url_encode_raw(s.trim())
}

/// То же, что url_encode, но текст берётся как есть, вместе с пробелами и переводами строк по краям:
/// для полей, где край — часть текста (отчёт о сбое кончается переводом строки, подсказка — пробелом).
pub fn url_encode_raw(s: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 15) as usize] as char);
            }
        }
    }
    out
}

// ---------------- папки и время ----------------

/// Папка с данными программы: настройки, кэш, обои, избранное, журнал.
/// Переносная версия (рядом с exe лежит portable.txt) хранит всё рядом с собой;
/// установленная — в %LOCALAPPDATA%\Hora (своя у каждого пользователя, писать в Program Files нельзя).
pub fn app_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        if exe_dir.join("portable.txt").is_file() {
            return exe_dir;
        }
        match local_app_data() {
            Some(base) => {
                let d = base.join("Hora");
                let _ = std::fs::create_dir_all(&d);
                d
            }
            None => exe_dir,
        }
    })
    .clone()
}

/// Папка «AppData\Local» текущего пользователя. Сначала спрашиваем саму Windows (так же делает
/// установщик, см. setup.rs): переменную окружения LOCALAPPDATA может подменить тот, кто запускает
/// программу, и тогда настройки, журнал и отчёты о сбое ушли бы в чужую папку. Переменная — только
/// запасной вариант, если Windows не ответила. В обычной жизни оба пути совпадают.
pub fn local_app_data() -> Option<PathBuf> {
    known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_LocalAppData)
        .or_else(|| std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(PathBuf::from))
}

/// Путь к «известной папке» Windows по её номеру (FOLDERID_…). None — Windows такой папки не назвала.
fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;
    let mut p: windows_sys::core::PWSTR = std::ptr::null_mut();
    // SAFETY: id — ссылка на постоянный GUID из windows-sys, p — наша переменная под ответ; описатель
    // пользователя null означает «текущий пользователь». При успехе p — строка UTF-16 с нулём на конце
    // в памяти, выделенной системой: читаем её только до нуля и копируем к себе. Освобождаем через
    // CoTaskMemFree ровно один раз и при любом исходе (так велит документация; null она принимает).
    let found = unsafe {
        let hr = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut p);
        let out = if hr >= 0 && !p.is_null() {
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            // путь берём как есть, без перекодирования: в имени профиля бывают любые символы
            Some(PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(p, n))))
        } else {
            None
        };
        windows_sys::Win32::System::Com::CoTaskMemFree(p as *const _);
        out
    };
    // относительный или пустой путь папкой данных быть не может
    found.filter(|path| path.is_absolute())
}

/// Сейчас — в секундах с 1970 года (если часы компьютера стоят раньше 1970-го — ноль).
pub fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ---------------- случайные числа ----------------

/// Простой и быстрый генератор случайных чисел (xorshift64*), без внешних библиотек.
pub struct Rng(u64);

impl Rng {
    /// Каждый раз новая последовательность: зерно — время в наносекундах и адрес в памяти.
    pub fn new() -> Self {
        let t = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        let addr = &t as *const u64 as u64;
        // «| 1»: с нулевым зерном xorshift выдавал бы одни нули
        Rng((t ^ addr.rotate_left(17)) | 1)
    }
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Случайное число от 0 до n − 1 (для n = 0 — всегда 0, чтобы не делить на ноль).
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

// ---------------- посылки от фоновых потоков окну ----------------
//
// Результаты фоновых потоков приходят окну сообщением с указателем в lParam. Сообщение в наше окно
// может послать любой процесс того же пользователя — поэтому указатель принимаем, только если сами
// его выдали (и того же типа), иначе мусорный lParam испортил бы память.

/// Выданные и ещё не забранные посылки: адрес и тип значения.
static PARCELS: std::sync::Mutex<Vec<(usize, std::any::TypeId)>> = std::sync::Mutex::new(Vec::new());

/// Упаковать значение для отправки окну (номер для lParam).
pub fn parcel_new<T: Send + 'static>(v: T) -> isize {
    let p = Box::into_raw(Box::new(v)) as usize;
    PARCELS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((p, std::any::TypeId::of::<T>()));
    p as isize
}

/// Забрать посылку по lParam — только если это наша посылка нужного типа.
pub fn parcel_take<T: 'static>(lp: isize) -> Option<T> {
    let mut g = PARCELS.lock().unwrap_or_else(|e| e.into_inner());
    let i = g.iter().position(|(p, t)| *p == lp as usize && *t == std::any::TypeId::of::<T>())?;
    g.swap_remove(i);
    drop(g);
    // SAFETY: запись (адрес, тип) нашлась в списке — значит, этот адрес выдал parcel_new::<T> через
    // Box::into_raw, и тип тот же. Запись убрана под замком, так что второй раз тот же адрес никто
    // не заберёт (ни этот поток, ни другой): память освобождается ровно один раз.
    Some(*unsafe { Box::from_raw(lp as *mut T) })
}

// ---------------- системные папки и права ----------------

/// Загрузить системную библиотеку только из System32 (не из папки рядом с exe — защита от подмены).
pub fn load_system_dll(name: &str) -> windows_sys::Win32::Foundation::HMODULE {
    use windows_sys::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    let name = wide(name);
    // SAFETY: name — наша строка UTF-16 с нулём на конце, живёт до конца функции; второй параметр
    // по правилам Windows должен быть пустым. Не нашлась — вернётся пустой указатель, его проверяет
    // тот, кто вызвал.
    unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) }
}

/// Процесс работает с правами администратора?
pub fn elevated() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // SAFETY: у функции нет параметров и условий вызова — она только отвечает «да» или «нет»
    *V.get_or_init(|| unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 })
}

/// Папка System32 — по ответу самой Windows, а не из переменной окружения SystemRoot:
/// переменные задаёт обычный пользователь, и процесс с правами администратора им верить не должен.
pub fn system_dir() -> Option<PathBuf> {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf = [0u16; 260];
    // SAFETY: передаём свой буфер и его настоящую длину — больше этой длины Windows не запишет
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    // 0 — ошибка; n не меньше длины буфера — путь не поместился (тогда n — сколько места нужно)
    if n == 0 || n >= buf.len() {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

// ---------------- журнал ----------------

/// Папка журнала, если она не та, что у app_dir() (см. set_log_dir).
static LOG_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Вести журнал в этой папке. Нужно помощнику обновления: он запущен из папки обновления, а писать
/// должен туда же, куда пишет сама программа, — иначе причину неудачи обновления негде прочитать.
pub fn set_log_dir(dir: PathBuf) {
    let _ = LOG_DIR.set(dir);
}

/// Папка данных программы, чей exe лежит по этому пути: у переносной (рядом portable.txt) — её
/// собственная папка, у установленной — %LOCALAPPDATA%\Hora. Ничего не создаёт: если папки ещё
/// нет, отвечает None (помощник обновления не должен заводить папки в профиле у переносной версии).
pub fn data_dir_of(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    if dir.join("portable.txt").is_file() {
        return Some(dir.to_path_buf());
    }
    // папку спрашиваем у Windows, а не у переменной окружения — как и в app_dir (см. local_app_data)
    let data = local_app_data()?.join("Hora");
    data.is_dir().then_some(data)
}

// В тестах журнал выключен с самого начала: иначе проверки писали бы в настоящий журнал
// пользователя (папка данных у тестов та же, что у установленной программы).
static LOG_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(!cfg!(test));

/// Включить/выключить журнал (процесс с правами администратора не пишет в профиль пользователя).
pub fn set_log(on: bool) {
    LOG_ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Журнал больше этого размера уходит в архив (wallclock.log.1), а основной начинается заново.
const LOG_LIMIT: u64 = 200 * 1024;

/// Имя архива журнала: к имени файла дописывается «.1» (wallclock.log → wallclock.log.1).
fn log_archive(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".1");
    PathBuf::from(s)
}

/// Ротация журнала: файл больше limit байт становится архивом «<имя>.1» (прежний архив
/// затирается), а запись продолжится в новый пустой файл с прежним именем. Так на диске лежит
/// не больше двух файлов, и свежая история не пропадает как раз тогда, когда она нужна.
/// Возвращает true, если файл убран с дороги.
fn rotate_log(path: &Path, limit: u64) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    if meta.len() <= limit {
        return false;
    }
    // переименование в Windows само заменяет уже лежащий архив — отдельно удалять его не нужно
    if std::fs::rename(path, log_archive(path)).is_ok() {
        return true;
    }
    // архив заменить не дали (например, он открыт в другой программе) — тогда, как раньше,
    // удаляем сам журнал: иначе он рос бы без конца
    std::fs::remove_file(path).is_ok()
}

/// Пишет строку с датой и временем в журнал wallclock.log в папке данных программы (app_dir).
/// Журнал не растёт без конца: после ~200 КБ он уходит в архив wallclock.log.1 (см. rotate_log).
pub fn log(msg: &str) {
    // HORA_DEBUG_LOG=<файл> — для проверок: писать и туда, даже там, где журнал обычно молчит
    // (помощник обновления). Процесс с правами администратора эту переменную не слушает: её задаёт
    // обычный пользователь, и так можно было бы дописать строки в любой файл системы.
    if let Some(p) = std::env::var_os("HORA_DEBUG_LOG").filter(|_| !elevated()) {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
            let t = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() % 100_000_000)
                .unwrap_or(0);
            let _ = writeln!(f, "{t:>9} [{}] {msg}", std::process::id());
        }
    }
    if !LOG_ON.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    // пишут несколько потоков (часы, обои, живые обои) — по очереди, иначе строки перемешиваются
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = LOG_DIR.get().cloned().unwrap_or_else(app_dir).join("wallclock.log");
    rotate_log(&path, LOG_LIMIT);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        // SAFETY: SYSTEMTIME — простая структура из чисел, нулевые байты для неё — обычное значение
        let mut st: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
        // SAFETY: st — наша переменная на стеке; функция только заполняет её и нигде не запоминает
        unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st) };
        let date = format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay);
        let time = format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond);
        // одной записью — строка целиком
        let _ = f.write_all(format!("{date} {time}  {msg}\n").as_bytes());
    }
}

// ---------------- память и графика ----------------

/// Отдаёт системе неиспользуемые страницы памяти процесса.
/// Это то, что видно в Диспетчере задач как «память» — после сброса там остаётся минимум.
pub fn trim_memory() {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    // SAFETY: обе функции получают только описатели, которые Windows выдаёт нашему же процессу
    // (его куча и он сам), — они верны всегда и не требуют закрытия. Вызывать можно из любого
    // потока: куча процесса сама следит за очерёдностью. Данные программы при этом не меняются.
    unsafe {
        // освобождённые куски кучи возвращаем системе, потом сбрасываем рабочий набор
        windows_sys::Win32::System::Memory::HeapCompact(windows_sys::Win32::System::Memory::GetProcessHeap(), 0);
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// Запускает GDI+ один раз на всё время работы программы и больше не выгружает:
/// повторные запуск/выгрузка GDI+ из разных потоков приводили к зависанию.
pub fn gdiplus() -> bool {
    use std::sync::OnceLock;
    static OK: OnceLock<bool> = OnceLock::new();
    // SAFETY: (1) библиотека берётся из System32 и больше не выгружается, поэтому адрес функции
    // верен до конца работы программы; (2) имя функции — строка с нулём на конце; (3) тип startup
    // и структура Input повторяют описание GdiplusStartup и GdiplusStartupInput из документации
    // Windows (cb — пустой указатель на функцию отладки); (4) token и Input живут на стеке до конца
    // вызова, третий параметр можно не давать, пока no_thread = 0. OnceLock пускает сюда один поток.
    *OK.get_or_init(|| unsafe {
        use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
        let lib = load_system_dll("gdiplus.dll");
        if lib.is_null() {
            return false;
        }
        #[repr(C)]
        struct Input {
            version: u32,
            cb: usize,
            no_thread: i32,
            no_codecs: i32,
        }
        let Some(f) = GetProcAddress(lib, c"GdiplusStartup".as_ptr().cast()) else {
            return false;
        };
        let startup: unsafe extern "system" fn(*mut usize, *const Input, *mut std::ffi::c_void) -> i32 = std::mem::transmute(f);
        let mut token = 0usize;
        startup(
            &mut token,
            &Input {
                version: 1,
                cb: 0,
                no_thread: 0,
                no_codecs: 0,
            },
            std::ptr::null_mut(),
        ) == 0
    })
}

/// Совпадают ли два прямоугольника (у RECT из Windows нет сравнения «==»).
pub fn same_rect(a: &windows_sys::Win32::Foundation::RECT, b: &windows_sys::Win32::Foundation::RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

/// Это картинка, которую программа умеет ставить на рабочий стол? Смотрим только на расширение.
pub fn is_image(p: &Path) -> bool {
    match p.extension().and_then(|e| e.to_str()) {
        Some(e) => matches!(e.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "bmp"),
        None => false,
    }
}

/// Один и тот же путь? Без учёта регистра букв и обратной черты на конце.
pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase();
    norm(a) == norm(b)
}

/// Windows на русском или на языке, где русский обычно понятнее английского.
pub(crate) fn system_ru() -> bool {
    // SAFETY: функция без параметров, только возвращает число — язык интерфейса Windows.
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3FF;
    // ru, uk, be, kk, uz, ky, tg, hy, az, ka
    matches!(id, 0x19 | 0x22 | 0x23 | 0x3F | 0x43 | 0x40 | 0x28 | 0x2B | 0x2C | 0x37)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::RECT;

    /// Чистая временная папка теста (в имени — номер процесса, чтобы параллельные запуски не мешали).
    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hora-util-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn data_dir_of_a_portable_copy_is_its_own_folder() {
        let dir = temp_dir("datadir");
        std::fs::write(dir.join("portable.txt"), "").unwrap();
        assert_eq!(data_dir_of(&dir.join("Hora.exe")), Some(dir.clone()));
        // без portable.txt папка программы данными не считается (ответ зависит от машины: None или …\Hora)
        std::fs::remove_file(dir.join("portable.txt")).unwrap();
        assert_ne!(data_dir_of(&dir.join("Hora.exe")), Some(dir.clone()));
        // у пути без папки спрашивать нечего
        assert_eq!(data_dir_of(Path::new("")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_app_data_comes_from_windows() {
        // Windows называет папку сама — без оглядки на переменные окружения
        let asked =
            known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_LocalAppData).expect("Windows должна назвать папку AppData\\Local");
        assert!(asked.is_absolute() && asked.is_dir(), "{}", asked.display());
        assert_eq!(local_app_data(), Some(asked.clone()), "ответ Windows важнее переменной окружения");
        // обычный путь не поменялся: там, где переменную никто не подменял, она указывает туда же
        // (переменные в тестах только читаем; сравниваем без учёта регистра и косой черты на конце)
        if let Some(env) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            let norm = |p: &Path| p.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
            assert_eq!(norm(&asked), norm(Path::new(&env)));
        }
        // папка данных установленной программы — внутри неё (если она вообще есть на этой машине)
        let dir = temp_dir("datadir-installed");
        if let Some(data) = data_dir_of(&dir.join("Hora.exe")) {
            assert_eq!(data, asked.join("Hora"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn url_encode_raw_keeps_the_edges() {
        // единственное отличие от url_encode — края не обрезаются
        assert_eq!(url_encode_raw("  two  words \t\n"), "%20%20two%20%20words%20%09%0A");
        assert_eq!(url_encode_raw("panic: boom\n"), "panic%3A%20boom%0A");
        assert_eq!(url_encode_raw(""), "");
        for s in ["", "AZaz09-_.~", "dark forest", "a&b=c/d?e#f+g%h", "Ташкент", "😀", "a\0b", "x\ny"] {
            assert_eq!(url_encode_raw(s), url_encode(s), "без пробелов по краям результат один: {s:?}");
        }
        assert_eq!(url_encode("  a b  "), url_encode_raw("a b"));
    }

    #[test]
    fn wide_strings() {
        assert_eq!(wide(""), [0], "пустая строка — один ноль");
        assert_eq!(wide("ab"), [0x61, 0x62, 0]);
        // кириллица — одно число, эмодзи — пара
        assert_eq!(wide("я😀"), [0x044F, 0xD83D, 0xDE00, 0]);
        // ноль внутри строки не теряется (WinAPI на нём остановится, но это забота вызывающего)
        assert_eq!(wide("a\0b"), [0x61, 0, 0x62, 0]);
    }

    #[test]
    fn wide_os_strings() {
        use std::os::windows::ffi::OsStringExt;
        assert_eq!(wide_os(OsStr::new("")), [0]);
        assert_eq!(wide_os(OsStr::new(r"C:\Обои\a.png")), wide(r"C:\Обои\a.png"));
        // имя файла с «половинкой пары» в обычную строку не превратить, а здесь оно доходит без потерь
        let odd = std::ffi::OsString::from_wide(&[0x61, 0xD800, 0x62]);
        assert_eq!(wide_os(&odd), [0x61, 0xD800, 0x62, 0]);
    }

    #[test]
    fn copy_to_buf_fits_and_cuts() {
        // короче буфера: строка, ноль, остальное не тронуто
        let mut b = [0xFFFFu16; 5];
        copy_to_buf(&mut b, "ab");
        assert_eq!(b, [0x61, 0x62, 0, 0xFFFF, 0xFFFF]);
        // ровно по размеру (4 знака + ноль)
        copy_to_buf(&mut b, "abcd");
        assert_eq!(b, [0x61, 0x62, 0x63, 0x64, 0]);
        // длиннее буфера — обрезается, последний элемент всегда ноль
        let mut b = [0xFFFFu16; 4];
        copy_to_buf(&mut b, "abcdefgh");
        assert_eq!(b, [0x61, 0x62, 0x63, 0]);
        // пустая строка — только ноль
        let mut b = [0xFFFFu16; 3];
        copy_to_buf(&mut b, "");
        assert_eq!(b, [0, 0xFFFF, 0xFFFF]);
    }

    #[test]
    fn copy_to_buf_tiny_buffers() {
        // буфер длиной 1 вмещает только ноль
        let mut one = [0xFFFFu16; 1];
        copy_to_buf(&mut one, "abc");
        assert_eq!(one, [0]);
        copy_to_buf(&mut one, "");
        assert_eq!(one, [0]);
        // пустой буфер: писать некуда — и программа не падает
        let mut none: [u16; 0] = [];
        copy_to_buf(&mut none, "abc");
    }

    #[test]
    fn copy_to_buf_does_not_split_emoji() {
        // «a» + эмодзи (два числа): в буфер из трёх влезла бы только первая половинка — её убираем
        let mut b = [0xFFFFu16; 3];
        copy_to_buf(&mut b, "a😀");
        assert_eq!(b, [0x61, 0, 0xFFFF]);
        // а когда места хватает, эмодзи остаётся целым
        let mut b = [0xFFFFu16; 4];
        copy_to_buf(&mut b, "a😀");
        assert_eq!(b, [0x61, 0xD83D, 0xDE00, 0]);
    }

    #[test]
    fn text_from_bytes_encodings() {
        let utf16 = |s: &str| -> Vec<u8> {
            [0xFF, 0xFE]
                .into_iter()
                .chain(s.encode_utf16().flat_map(u16::to_le_bytes))
                .collect()
        };
        assert_eq!(text_from_bytes(b""), "");
        assert_eq!(text_from_bytes("обои = 1\nb".as_bytes()), "обои = 1\nb");
        // метка UTF-8 в начале снимается
        assert_eq!(text_from_bytes(&[&[0xEF, 0xBB, 0xBF][..], "тема".as_bytes()].concat()), "тема");
        assert_eq!(text_from_bytes(&[0xEF, 0xBB, 0xBF]), "", "одна метка — пустой текст");
        // «Юникод» Блокнота: UTF-16LE с меткой; эмодзи (пара) собирается обратно
        assert_eq!(text_from_bytes(&utf16("город = Ташкент\r\nx 😀")), "город = Ташкент\r\nx 😀");
        assert_eq!(text_from_bytes(&[0xFF, 0xFE]), "");
        // оборванный на полуслове файл: лишний байт отбрасывается, остальное читается
        let mut cut = utf16("ab");
        cut.push(0x63);
        assert_eq!(text_from_bytes(&cut), "ab");
        // битые байты не роняют чтение: вместо них знак-заглушка, соседний текст цел
        assert_eq!(text_from_bytes(&[b'a', 0xFF, b'b']), "a\u{fffd}b");
        assert_eq!(
            text_from_bytes(&[0xFF, 0xFE, 0x61, 0x00, 0x00, 0xD8]),
            "a\u{fffd}",
            "одинокая половинка пары"
        );
        // метка не в начале — обычные данные, не признак кодировки
        assert_eq!(text_from_bytes(&[b'a', 0xEF, 0xBB, 0xBF]), "a\u{feff}");
    }

    #[test]
    fn url_encode_rules() {
        assert_eq!(url_encode(""), "");
        assert_eq!(url_encode("AZaz09-_.~"), "AZaz09-_.~", "разрешённые знаки не трогаются");
        assert_eq!(url_encode("dark forest"), "dark%20forest");
        assert_eq!(
            url_encode("  two  words \t\n"),
            "two%20%20words",
            "края обрезаны, пробелы внутри — нет"
        );
        // знаки, которые в адресе что-то значат, обязаны быть закодированы — иначе запрос «развалится»
        assert_eq!(url_encode("a&b=c/d?e#f+g%h"), "a%26b%3Dc%2Fd%3Fe%23f%2Bg%25h");
        assert_eq!(url_encode("\"<>'"), "%22%3C%3E%27");
        // не-латиница — по байтам UTF-8, шестнадцатеричные цифры заглавные
        assert_eq!(url_encode("Ташкент"), "%D0%A2%D0%B0%D1%88%D0%BA%D0%B5%D0%BD%D1%82");
        assert_eq!(url_encode("😀"), "%F0%9F%98%80");
        assert_eq!(url_encode("a\0b"), "a%00b");
    }

    #[test]
    fn parcel_roundtrip() {
        let p = parcel_new(String::from("привет"));
        assert_ne!(p, 0);
        assert_eq!(parcel_take::<String>(p).as_deref(), Some("привет"));
        assert_eq!(parcel_take::<String>(p), None, "вторая попытка забрать ту же посылку");
    }

    #[test]
    fn parcel_rejects_foreign_numbers() {
        // такие lParam мог бы прислать чужой процесс: мы их не выдавали
        for lp in [0isize, 1, -1, 0x1234_5678, isize::MAX, isize::MIN] {
            assert_eq!(parcel_take::<u32>(lp), None, "{lp}");
        }
        // «соседний» адрес рядом с настоящей посылкой — тоже чужой
        let p = parcel_new(7u64);
        assert_eq!(parcel_take::<u64>(p + 8), None);
        assert_eq!(parcel_take::<u64>(p), Some(7));
    }

    #[test]
    fn parcel_wrong_type_keeps_parcel() {
        let p = parcel_new((1.5f64, 2.5f64, Ok::<u32, String>(3)));
        assert!(parcel_take::<String>(p).is_none(), "не тот тип");
        assert!(parcel_take::<(f64, f64)>(p).is_none(), "похожий, но другой тип");
        // посылка осталась и отдаётся тому, кто назвал верный тип
        assert_eq!(parcel_take::<(f64, f64, Result<u32, String>)>(p), Some((1.5, 2.5, Ok(3))));
        assert!(parcel_take::<(f64, f64, Result<u32, String>)>(p).is_none());
    }

    #[test]
    fn parcel_frees_value_exactly_once() {
        // счётчик ссылок показывает, что значение не потеряно и не освобождено дважды
        let a = std::sync::Arc::new(5u8);
        let p = parcel_new(a.clone());
        assert_eq!(std::sync::Arc::strong_count(&a), 2, "пока посылка в пути, значение живо");
        let got = parcel_take::<std::sync::Arc<u8>>(p).unwrap();
        assert_eq!(*got, 5);
        drop(got);
        assert_eq!(std::sync::Arc::strong_count(&a), 1);
        // как в main.rs: окно уже закрыто, отправитель сам забирает и выбрасывает посылку
        let p = parcel_new(a.clone());
        drop(parcel_take::<std::sync::Arc<u8>>(p));
        assert_eq!(std::sync::Arc::strong_count(&a), 1);
    }

    #[test]
    fn parcels_from_many_threads() {
        // посылки делают фоновые потоки, забирает другой поток — номера не путаются
        let senders: Vec<_> = (0..8u32).map(|i| std::thread::spawn(move || (i, parcel_new(vec![i; 3])))).collect();
        for h in senders {
            let (i, p) = h.join().unwrap();
            assert_eq!(parcel_take::<Vec<u32>>(p), Some(vec![i; 3]));
        }
    }

    #[test]
    fn rng_below_bounds() {
        let mut r = Rng(0x1234_5678_9ABC_DEF1); // постоянное зерно: тест каждый раз один и тот же
        for _ in 0..100 {
            assert_eq!(r.below(0), 0, "n = 0 не делит на ноль");
            assert_eq!(r.below(1), 0, "из одного варианта выбирать не из чего");
        }
        // всегда меньше n, и за много попыток выпадает каждое значение, включая 0 и n − 1
        let mut seen = [false; 7];
        for _ in 0..2000 {
            let x = r.below(7);
            assert!(x < 7);
            seen[x] = true;
        }
        assert_eq!(seen, [true; 7]);
        assert!((0..1000).all(|_| r.below(usize::MAX) < usize::MAX));
        assert!((0..1000).all(|_| r.below(2) < 2));
    }

    #[test]
    fn rng_is_not_stuck() {
        // зерно всегда нечётное (не ноль), иначе генератор выдавал бы одни нули
        let mut r = Rng::new();
        assert_eq!(r.0 & 1, 1);
        let first: Vec<u64> = (0..8).map(|_| r.next()).collect();
        assert!(first.windows(2).all(|w| w[0] != w[1]), "числа подряд не повторяются: {first:?}");
        // одинаковое зерно — одинаковая последовательность, разное — разная
        let seq = |seed: u64| -> Vec<u64> {
            let mut r = Rng(seed);
            (0..5).map(|_| r.next()).collect()
        };
        assert_eq!(seq(41), seq(41));
        assert_ne!(seq(41), seq(43));
    }

    #[test]
    fn images_by_extension() {
        for ok in ["a.jpg", "A.JPG", "b.JpEg", "c.png", "d.bmp", r"C:\Обои\зима.PNG", "два.слова.jpeg"] {
            assert!(is_image(Path::new(ok)), "{ok}");
        }
        // gif/webp программа не ставит; «png» и «.png» — это имена без расширения
        for no in [
            "e.gif",
            "f.webp",
            "g.mp4",
            "noext",
            "png",
            ".png",
            "a.png.txt",
            "a.jpg.tmp",
            r"папка.png\файл",
            "",
            "a.",
        ] {
            assert!(!is_image(Path::new(no)), "{no}");
        }
    }

    #[test]
    fn rects() {
        let r = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let copy = r;
        assert!(same_rect(&r, &copy));
        assert!(!same_rect(&r, &RECT { left: 0, ..r }));
        assert!(!same_rect(&r, &RECT { top: 1, ..r }));
        assert!(!same_rect(&r, &RECT { right: 1920, ..r }));
        assert!(!same_rect(&r, &RECT { bottom: 1200, ..r }));
    }

    #[test]
    fn system_dir_is_system32() {
        let d = system_dir().expect("Windows должна назвать свою системную папку");
        assert!(d.is_absolute() && d.is_dir(), "{}", d.display());
        let name = d.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.eq_ignore_ascii_case("System32"), "{}", d.display());
        // оттуда по полным путям запускаются cmd и ping при удалении программы (setup.rs)
        assert!(d.join("cmd.exe").is_file() && d.join("PING.EXE").is_file());
    }

    #[test]
    fn log_archive_name() {
        assert_eq!(
            log_archive(Path::new(r"C:\Данные\Hora\wallclock.log")),
            Path::new(r"C:\Данные\Hora\wallclock.log.1")
        );
    }

    #[test]
    fn log_rotation() {
        let dir = temp_dir("rotate");
        let log = dir.join("wallclock.log");
        let old = dir.join("wallclock.log.1");

        // файла ещё нет — делать нечего
        assert!(!rotate_log(&log, 10));
        assert!(!log.exists() && !old.exists());

        // маленький и ровно «по границе» — остаётся на месте
        std::fs::write(&log, "0123456789").unwrap();
        assert!(!rotate_log(&log, 10));
        assert!(!rotate_log(&log, 1000));
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "0123456789");
        assert!(!old.exists());

        // перерос — уходит в архив целиком, основного файла больше нет (его создаст следующая запись)
        std::fs::write(&log, "первая история").unwrap();
        assert!(rotate_log(&log, 10));
        assert!(!log.exists());
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "первая история");

        // новый журнал пока мал — архив не трогается
        std::fs::write(&log, "new").unwrap();
        assert!(!rotate_log(&log, 10));
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "первая история");

        // снова перерос — прежний архив затирается новым, третьего файла не появляется
        std::fs::write(&log, "вторая история, подлиннее").unwrap();
        assert!(rotate_log(&log, 10));
        assert!(!log.exists());
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "вторая история, подлиннее");
        let names: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(names, ["wallclock.log.1"]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_rotation_when_archive_is_blocked() {
        // на месте архива лежит то, что заменить нельзя (здесь — папка): журнал всё равно не должен
        // расти без конца, поэтому он просто удаляется, как делала программа раньше
        let dir = temp_dir("rotate-blocked");
        let log = dir.join("wallclock.log");
        std::fs::create_dir_all(dir.join("wallclock.log.1")).unwrap();
        std::fs::write(&log, "слишком длинный журнал").unwrap();
        assert!(rotate_log(&log, 10));
        assert!(!log.exists());
        assert!(dir.join("wallclock.log.1").is_dir(), "чужое на месте архива не тронуто");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_limit_is_200_kb() {
        // настоящая граница: 200 КБ — ещё пишем в тот же файл, на байт больше — в архив
        let dir = temp_dir("rotate-limit");
        let log = dir.join("wallclock.log");
        std::fs::write(&log, vec![b'x'; LOG_LIMIT as usize]).unwrap();
        assert!(!rotate_log(&log, LOG_LIMIT));
        std::fs::write(&log, vec![b'x'; LOG_LIMIT as usize + 1]).unwrap();
        assert!(rotate_log(&log, LOG_LIMIT));
        assert_eq!(std::fs::metadata(dir.join("wallclock.log.1")).unwrap().len(), LOG_LIMIT + 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
