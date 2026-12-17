// Обновления Hora: проверка последнего выпуска на GitHub, скачивание, проверка подписи, замена программы.
//
// Безопасность: обновление ставится, только если подпись файла (ECDSA P-256 над SHA-256) сходится с
// открытым ключом, встроенным в программу. Закрытый ключ есть только у автора (tools\sign-release.ps1),
// так что даже подменённый на GitHub файл установлен не будет.
//
// Как меняется программа (её файл занят, пока она работает):
//   1) работающая Hora скачивает новую версию в <папка данных>\update и запускает её с
//      --update-coordinator <путь к Hora.exe> <номер процесса>, после чего закрывается;
//   2) новая версия ждёт, пока старая закроется, ставит себя на её место (для установки «для всех»
//      это делает отдельный процесс с правами администратора: --update-apply-admin) и запускает её.
//
// Скачанный файл лежит в папке пользователя, куда может писать любая его программа. Поэтому:
//   • проверка идёт «под замком» (lock_verified): файл открыт так, что его нельзя переписать,
//     удалить или переименовать, и проверяется именно то, что прочитано через этот замок;
//   • замок держится до самого запуска — и обычного (start), и с правами администратора (coordinator);
//   • подпись привязана к номеру версии: внутри файла должна быть ровно та версия, которую ждём
//     (иначе настоящий, но старый подписанный установщик приняли бы за обновление — «откат»);
//   • на место программы пишутся те самые байты, что прочитаны через замок и на которых проверена
//     подпись (Verified.data), — файл не читается второй раз ни по имени, ни с диска. Так итог не
//     зависит от того, куда к этому времени ведёт имя файла и насколько строго диск держит замок.
//
// Замена файла программы не оставляет его «наполовину записанным»: новая версия целиком пишется
// рядом (Hora.exe.new), сбрасывается на диск и одним переименованием встаёт на место прежней.
// Оборвалось раньше — прежний Hora.exe цел.

use crate::i18n::tr;
use crate::util::log;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

const API_LATEST: &str = "https://api.github.com/repos/dark-knight-soul/hora/releases/latest";
const DOWNLOAD_PREFIX: &str = "https://github.com/dark-knight-soul/hora/releases/download/";
const ASSET: &str = "HoraSetup.exe";

/// Открытый ключ подписи выпусков (BCRYPT_ECCPUBLIC_BLOB: «ECS1», 32, X, Y) — см. tools\new-signing-key.ps1.
const PUBKEY: [u8; 72] = [
    0x45, 0x43, 0x53, 0x31, 0x20, 0x00, 0x00, 0x00, 0x60, 0x3B, 0xA4, 0x79, 0x7A, 0xA1, 0x39, 0xA7, 0x43, 0x48, 0xC4, 0x13, 0xFD, 0xAB,
    0x3B, 0x21, 0x2E, 0x1E, 0x15, 0x96, 0xCA, 0xA3, 0x34, 0xA8, 0x52, 0x32, 0xD3, 0x84, 0xD5, 0xE1, 0x89, 0x81, 0xBF, 0xB4, 0xD3, 0x24,
    0x8D, 0xBF, 0x09, 0x17, 0x1C, 0xF9, 0xD2, 0xF3, 0x40, 0x88, 0x12, 0x27, 0xA1, 0x69, 0xC2, 0x32, 0x3F, 0x95, 0xE4, 0x66, 0xF7, 0x6E,
    0x6A, 0xAB, 0x96, 0xC5, 0xF8, 0x27,
];

/// Найденный выпуск новее текущей версии.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub exe_url: String,
    pub sig_url: String,
    pub page: String,
}

/// Текущая версия программы (HORA_PRETEND_VERSION — только для проверки обновления на тестовой копии).
pub fn current() -> String {
    std::env::var("HORA_PRETEND_VERSION")
        .ok()
        .filter(|v| parse_version(v).is_some())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
}

fn parse_version(v: &str) -> Option<Vec<u32>> {
    let parts: Option<Vec<u32>> = v.trim().trim_start_matches('v').split('.').map(|p| p.parse().ok()).collect();
    parts.filter(|p| !p.is_empty() && p.len() <= 4)
}

/// Найденная версия могла устареть (проверка раз в сутки, а окно могли не закрывать днями):
/// перед установкой ещё раз спрашиваем GitHub о самой последней и ставим её — иначе
/// обновление шло бы по ступенькам 0.4 → 0.5 → 0.6. Нет связи — ставим найденную раньше.
/// (Спрашиваем всегда настоящий releases/latest, без тестовой подмены HORA_UPDATE_API.)
pub fn freshest(found: Release) -> Release {
    let latest = crate::http::get_text(API_LATEST).ok().and_then(|json| release_from_json(&json));
    match latest {
        Some(l) if newer(&l.version, &found.version) && newer(&l.version, &current()) => {
            crate::util::log(&format!(
                "обновления: пока ждали, вышла {} — ставлю её вместо {}",
                l.version, found.version
            ));
            l
        }
        _ => found,
    }
}

/// a новее b?
pub fn newer(a: &str, b: &str) -> bool {
    match (parse_version(a), parse_version(b)) {
        (Some(mut x), Some(mut y)) => {
            let n = x.len().max(y.len());
            x.resize(n, 0);
            y.resize(n, 0);
            x > y
        }
        _ => false,
    }
}

/// Строковые значения ключа в JSON, по порядку и на любой глубине вложенности.
/// Текст разбирается по строкам JSON, а не поиском подстроки: слово «ключ» внутри чужого значения
/// (например, в описании выпуска, которое пишет человек) ключом не считается, а значение с
/// кавычками внутри читается целиком.
fn json_values(json: &str, key: &str) -> Vec<String> {
    crate::json::all_strings(json, key)
}

/// Спросить GitHub о последнем выпуске. Ok(None) — уже последняя версия.
pub fn check() -> Result<Option<Release>, String> {
    // HORA_UPDATE_API — только для проверки обновления на тестовой копии (и только этот репозиторий)
    let api = std::env::var("HORA_UPDATE_API")
        .ok()
        .filter(|u| u.starts_with("https://api.github.com/repos/dark-knight-soul/hora/releases/"))
        .unwrap_or_else(|| API_LATEST.to_string());
    let json = crate::http::get_text(&api)?;
    let version = release_version(&json)?;
    if !newer(&version, &current()) {
        return Ok(None);
    }
    release_files(&json, version).map(Some)
}

/// Версия выпуска из ответа GitHub.
fn release_version(json: &str) -> Result<String, String> {
    let tag = json_values(json, "tag_name")
        .into_iter()
        .next()
        .ok_or_else(|| tr("не удалось прочитать ответ GitHub").to_string())?;
    let version = tag.trim_start_matches('v').to_string();
    // Только цифры и точки: номер версии потом попадает в имя файла и в адрес загрузки, а
    // parse_version простил бы пробелы по краям, перевод строки и знак «+» перед числом.
    let plain = version.bytes().all(|c| c.is_ascii_digit() || c == b'.');
    if !plain || parse_version(&version).is_none() {
        return Err(tr("не удалось прочитать ответ GitHub").to_string());
    }
    Ok(version)
}

/// Ссылки на установщик и подпись — только из папки загрузок ИМЕННО ЭТОГО выпуска этого
/// репозитория: …/releases/download/<тег>/HoraSetup.exe и рядом .sig, где тег — найденная версия
/// (с буквой v или без). Адрес сверяется целиком, а не «начинается с… и кончается на…»: ссылку
/// на файл другого выпуска, во вложенную папку или с хвостом после имени не примем. Оба файла —
/// из одной папки.
fn release_files(json: &str, version: String) -> Result<Release, String> {
    let urls = json_values(json, "browser_download_url");
    let found = [format!("v{version}"), version.clone()].into_iter().find_map(|tag| {
        let exe_url = format!("{DOWNLOAD_PREFIX}{tag}/{ASSET}");
        let sig_url = format!("{exe_url}.sig");
        (urls.contains(&exe_url) && urls.contains(&sig_url)).then_some((exe_url, sig_url))
    });
    match found {
        Some((exe_url, sig_url)) => Ok(Release {
            page: format!("https://github.com/dark-knight-soul/hora/releases/tag/v{version}"),
            version,
            exe_url,
            sig_url,
        }),
        None => Err(tr("в новом выпуске нет подписанного установщика").to_string()),
    }
}

fn release_from_json(json: &str) -> Option<Release> {
    release_files(json, release_version(json).ok()?).ok()
}

/// Подпись data сходится с открытым ключом pubkey (того же вида, что PUBKEY)?
///
/// Программа зовёт эту функцию только с ключом выпусков PUBKEY: из единственного места —
/// lock_verified_with, а туда ключ передают lock_verified и lock_own. Ключ вынесен в параметр ради
/// тестов: закрытого ключа выпусков у них нет, поэтому весь путь «подписанный файл → проверка →
/// замена» они проходят со своим ключом, созданным на один прогон.
fn verify_with(pubkey: &[u8; 72], data: &[u8], sig: &[u8]) -> bool {
    use windows_sys::Win32::Security::Cryptography::*;
    if sig.len() != 64 {
        return false;
    }
    // Длину Windows принимает 32-битным числом. Файл, который в него не помещается, не проверяем
    // вовсе: молча отбросить старшие разряды значило бы проверить подпись только начала файла.
    let Ok(data_len) = u32::try_from(data.len()) else { return false };
    // SAFETY: все указатели — на наши буферы, и длина каждого названа настоящая: data и sig живут
    // дольше вызова, hash и key — переменные на стеке, pubkey — ссылка на 72 байта. Длина data
    // проверена выше: в u32 она помещается без потерь. Готовые описатели алгоритмов
    // (BCRYPT_…_ALG_HANDLE) постоянные, закрывать их не нужно. Ключ появляется только при
    // успешном импорте и уничтожается ровно один раз — на единственном пути после него.
    unsafe {
        let mut hash = [0u8; 32];
        if BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null(),
            0,
            data.as_ptr(),
            data_len,
            hash.as_mut_ptr(),
            32,
        ) != 0
        {
            return false;
        }
        let mut key: BCRYPT_KEY_HANDLE = std::ptr::null_mut();
        if BCryptImportKeyPair(
            BCRYPT_ECDSA_P256_ALG_HANDLE,
            std::ptr::null_mut(),
            BCRYPT_ECCPUBLIC_BLOB,
            &mut key,
            pubkey.as_ptr(),
            pubkey.len() as u32,
            0,
        ) != 0
        {
            return false;
        }
        let ok = BCryptVerifySignature(key, std::ptr::null(), hash.as_ptr(), 32, sig.as_ptr(), 64, 0) == 0;
        BCryptDestroyKey(key);
        ok
    }
}

fn update_dir() -> PathBuf {
    crate::util::app_dir().join("update")
}

/// Версия «1.2.3» → четыре числа, как в ресурсе версии exe (хвост вроде «-rc1» отбрасывается).
fn v4(v: &str) -> Option<[u32; 4]> {
    let core = v.trim().trim_start_matches('v').split(['-', '+']).next().unwrap_or("");
    let p = parse_version(core)?;
    let mut out = [0u32; 4];
    out[..p.len()].copy_from_slice(&p);
    Some(out)
}

/// Версия самой работающей программы (настоящая, без тестовой подмены HORA_PRETEND_VERSION).
fn own_v4() -> Option<[u32; 4]> {
    v4(env!("CARGO_PKG_VERSION"))
}

/// Номер версии, вписанный в exe при сборке (ресурс версии, его кладёт build.rs).
fn embedded_version(data: &[u8]) -> Option<[u32; 4]> {
    let key: Vec<u8> = "VS_VERSION_INFO".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut from = 0;
    while from + key.len() <= data.len() {
        let i = from + data[from..].windows(key.len()).position(|w| w == key.as_slice())?;
        let after = i + key.len();
        // за ключом — ноль на конце и выравнивание, дальше VS_FIXEDFILEINFO с меткой 0xFEEF04BD
        for at in (after..after + 8).step_by(2) {
            let u = |o: usize| data.get(at + o..at + o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            if u(0) == Some(0xFEEF_04BD) {
                let (ms, ls) = (u(8)?, u(12)?);
                return Some([ms >> 16, ms & 0xFFFF, ls >> 16, ls & 0xFFFF]);
            }
        }
        from = i + 2;
    }
    None
}

/// Самый большой файл программы, с которым работаем (скачиваем, проверяем, ставим на место).
const EXE_LIMIT: u64 = 64 << 20;

/// Открыть файл «под замком»: пока он открыт, файл нельзя ни переписать, ни удалить, ни
/// переименовать (то есть подменить другим) — а читать и запускать можно.
pub(crate) fn lock_file(p: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).share_mode(1).open(p) // 1 = FILE_SHARE_READ: другим — только чтение
}

/// Взять файл под замок и прочитать его целиком ЧЕРЕЗ этот замок. Дальше работаем с прочитанным:
/// что бы потом ни сделали с именем файла, на место программы ляжет именно это содержимое.
pub(crate) fn read_locked(p: &Path) -> std::io::Result<(File, Vec<u8>)> {
    use std::io::Read;
    let lock = lock_file(p)?;
    let mut data = Vec::new();
    (&lock).take(EXE_LIMIT + 1).read_to_end(&mut data)?;
    if data.len() as u64 > EXE_LIMIT {
        return Err(std::io::Error::other(tr("файл слишком большой")));
    }
    Ok((lock, data))
}

/// Файл подписи лежит рядом с установщиком: «Hora-1.2.3.exe.sig».
fn sig_path(exe: &Path) -> PathBuf {
    let mut s = exe.as_os_str().to_owned();
    s.push(".sig");
    PathBuf::from(s)
}

fn bad_signature() -> String {
    tr("подпись обновления не сходится — установка отменена").to_string()
}

fn wrong_version() -> String {
    tr("в установщике не та версия, что объявлена, — установка отменена").to_string()
}

/// Проверенный файл обновления.
struct Verified {
    /// Замок: пока он жив, по этому пути лежит проверенный файл.
    lock: File,
    /// Содержимое, прочитанное через замок: подпись проверена именно на этих байтах, и на место
    /// программы пишутся они же (а не то, что было бы прочитано с диска позже).
    data: Vec<u8>,
    /// Номер версии внутри файла.
    version: [u32; 4],
}

/// Взять скачанный установщик под замок и проверить то, что прочитано ЧЕРЕЗ ЭТОТ ЗАМОК: подпись
/// и номер версии внутри файла. Пока возвращённый замок жив, по этому пути лежит проверенный файл.
fn lock_verified(exe: &Path) -> Result<Verified, String> {
    lock_verified_with(exe, &PUBKEY)
}

/// То же с открытым ключом в параметре. Программа всегда передаёт PUBKEY (см. verify_with).
fn lock_verified_with(exe: &Path, pubkey: &[u8; 72]) -> Result<Verified, String> {
    use std::io::Read;
    let lock = lock_file(exe).map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    (&lock).take(EXE_LIMIT + 1).read_to_end(&mut data).map_err(|e| e.to_string())?;
    let sig = std::fs::read(sig_path(exe)).map_err(|_| bad_signature())?;
    if data.len() as u64 > EXE_LIMIT || !verify_with(pubkey, &data, &sig) {
        return Err(bad_signature());
    }
    let version = embedded_version(&data).ok_or_else(wrong_version)?;
    Ok(Verified { lock, data, version })
}

/// Внутри проверенного файла ровно объявленная версия? Подписанный, но старый установщик — не
/// обновление.
fn with_version(v: Verified, declared: Option<[u32; 4]>) -> Result<Verified, String> {
    if Some(v.version) == declared {
        Ok(v)
    } else {
        Err(wrong_version())
    }
}

/// Версия внутри проверенного файла новее cur? Такая же, старее или cur неизвестна — это не
/// обновление (старее — «откат» на прежнюю версию с уже закрытыми ошибками).
fn newer_than(v: Verified, cur: Option<[u32; 4]>) -> Result<Verified, String> {
    if cur.map(|cur| v.version > cur).unwrap_or(false) {
        Ok(v)
    } else {
        Err(wrong_version())
    }
}

/// Скачать новую версию, проверить подпись и номер версии. Возвращает путь к проверенному exe.
pub fn download(r: &Release) -> Result<PathBuf, String> {
    let dir = update_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let exe = dir.join(format!("Hora-{}.exe", r.version));
    let sig = sig_path(&exe);
    crate::http::download_file(&r.exe_url, &exe, EXE_LIMIT as usize)?;
    crate::http::download_file(&r.sig_url, &sig, 1024)?;
    // внутри должна быть ровно объявленная версия: подписанный, но старый установщик — не обновление
    // (замок нужен только на время проверки: ниже файл, не прошедший её, удаляется)
    let checked = lock_verified(&exe).and_then(|v| with_version(v, v4(&r.version))).map(drop);
    if let Err(e) = checked {
        let _ = std::fs::remove_file(&exe);
        let _ = std::fs::remove_file(&sig);
        log(&format!("обновление: {e} — файл удалён, ничего не установлено"));
        return Err(e);
    }
    // подпись остаётся лежать рядом: перед каждым запуском файл проверяется заново (start, coordinator)
    Ok(exe)
}

/// Запустить замену программы новой версией (после этого работающую Hora надо закрыть).
pub fn start(new_exe: &Path) -> Result<(), String> {
    // со скачивания прошло время, а файл лежит в папке пользователя — проверяем его ещё раз
    // и держим под замком, пока Windows не запустит именно его
    let _checked = newer_than(lock_verified(new_exe)?, v4(&current()))?;
    let target = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(new_exe)
        .arg("--update-coordinator")
        .arg(&target)
        .arg(std::process::id().to_string())
        .current_dir(new_exe.parent().unwrap_or(Path::new(".")))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Убрать скачанное прошлым обновлением (при запуске уже новой версии).
pub fn cleanup() {
    // свежие файлы (моложе 10 минут) не трогаем: обновление, возможно, ещё идёт —
    // например, ждёт подтверждения прав администратора
    let dir = update_dir();
    let busy = std::fs::read_dir(&dir)
        .map(|it| {
            it.flatten().any(|e| {
                e.metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .map(|d| d.as_secs() < 600)
                    .unwrap_or(true)
            })
        })
        .unwrap_or(false);
    if !busy {
        let _ = std::fs::remove_dir_all(dir);
    }
}

// ---------------- замена файла программы ----------------

/// Сколько раз и с какой паузой пробовать: файл программы может быть ещё занят (она закрывается,
/// его смотрит антивирус).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Retry {
    pub tries: u32,
    pub pause: Duration,
}

/// Обновление ждёт закрывающуюся программу до 15 секунд.
const REPLACE_RETRY: Retry = Retry {
    tries: 60,
    pause: Duration::from_millis(250),
};

/// Почему файл не встал на место. В обоих случаях прежний файл цел.
#[derive(Debug, PartialEq)]
pub(crate) enum PlaceError {
    /// Не записалась копия рядом (нет места, нет прав, мешает другая программа).
    Write(String),
    /// Копия записана, но поставить её на место не дали: прежний файл занят.
    Swap(String),
}

impl PlaceError {
    /// Что ответила Windows.
    pub(crate) fn detail(&self) -> &str {
        match self {
            PlaceError::Write(e) | PlaceError::Swap(e) => e,
        }
    }
}

impl std::fmt::Display for PlaceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlaceError::Write(e) => write!(f, "не записался новый файл рядом с программой: {e}"),
            PlaceError::Swap(e) => write!(f, "файл программы занят, заменить его не дали: {e}"),
        }
    }
}

/// Имя временной копии рядом с рабочим файлом: «Hora.exe» → «Hora.exe.new».
fn new_path(target: &Path) -> PathBuf {
    let mut s = target.as_os_str().to_owned();
    s.push(".new");
    PathBuf::from(s)
}

/// Записать data в файл new и дождаться, пока он действительно окажется на диске.
fn write_new(data: &[u8], new: &Path) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    if data.is_empty() {
        // пустой «exe» на место программы не ставим
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    // хвост от прошлой неудачи (выключили питание посреди записи) — убрать и писать заново
    match std::fs::remove_file(new) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    // Только новый файл (create_new) и без доступа для других, пока пишем (share_mode 0).
    // Права доступа не задаём: файл получает их от папки — в Program Files это «менять может
    // только администратор», то же, что у самого Hora.exe.
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).share_mode(0).open(new)?;
    f.write_all(data)?;
    // без этого после сбоя питания на месте программы мог бы оказаться файл с пустым содержимым
    f.sync_all()
}

/// Поставить готовый файл new на место target одним переименованием.
fn swap_in(new: &Path, target: &Path) -> std::io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};
    let from = crate::util::wide_os(new.as_os_str());
    let to = crate::util::wide_os(target.as_os_str());
    // SAFETY: оба пути — наши строки UTF-16 с нулём на конце, они живут до конца вызова; Windows
    // их только читает. Итог узнаём по возвращённому числу, код ошибки берём сразу после вызова.
    let ok = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Поставить data на место target так, чтобы там никогда не оказался недописанный файл: целиком
/// записать рядом («Hora.exe.new»), сбросить на диск и одним переименованием заменить прежний.
/// Переименование внутри одной папки диск делает «всё или ничего»: что бы ни случилось (питание,
/// нехватка места, антивирус), на месте остаётся либо прежний файл, либо новый целиком.
/// Не вышло — прежний файл не тронут, временная копия убрана.
///
/// Пишется только содержимое: метка «скачано из интернета» (поток Zone.Identifier) у нового файла
/// не появляется, а старый файл со всеми его метками уходит целиком.
pub(crate) fn put_in_place(data: &[u8], target: &Path, retry: Retry) -> Result<(), PlaceError> {
    let new = new_path(target);
    let mut written = false;
    let mut last = PlaceError::Write(String::new());
    for attempt in 0..retry.tries.max(1) {
        if attempt > 0 {
            std::thread::sleep(retry.pause);
        }
        if !written {
            if let Err(e) = write_new(data, &new) {
                last = PlaceError::Write(e.to_string());
                continue;
            }
            written = true;
        }
        // прежний файл может быть ещё занят закрывающейся программой — тогда пробуем снова
        match swap_in(&new, target) {
            Ok(()) => return Ok(()),
            Err(e) => last = PlaceError::Swap(e.to_string()),
        }
    }
    let _ = std::fs::remove_file(&new);
    Err(last)
}

/// Поставить себя на место target (файл может быть ещё занят закрывающейся программой).
fn replace(target: &Path) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    // свой файл читаем через замок: по дороге его не подменят
    let (_lock, data) = read_locked(&me).map_err(|e| e.to_string())?;
    put_in_place(&data, target, REPLACE_RETRY).map_err(|e| e.to_string())
}

/// Дождаться выхода процесса (не дольше 20 с).
fn wait_exit(pid: u32) {
    use windows_sys::Win32::System::Threading::*;
    // SAFETY: OpenProcess отдаёт либо наш собственный описатель процесса, либо пустой указатель
    // (процесс уже вышел или к нему нет доступа) — пустой проверяем. С описателем только ждём
    // и закрываем его ровно один раз; чужая память не читается.
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            WaitForSingleObject(h, 20_000);
            windows_sys::Win32::Foundation::CloseHandle(h);
        }
    }
}

// ---------------- помощник обновления ----------------

/// Заменять можно только Hora.exe (а не любой файл из командной строки).
fn is_hora_exe(target: &Path) -> bool {
    target
        .file_name()
        .map(|n| n.to_string_lossy().eq_ignore_ascii_case("Hora.exe"))
        .unwrap_or(false)
}

/// Всё, что помощник обновления делает «снаружи»: папки Windows, запрос прав администратора,
/// реестр, запуск программы, журнал. Вынесено, чтобы порядок шагов и ответы на каждую неудачу
/// проверялись тестами на временной папке — без UAC, реестра и запуска настоящей программы.
trait Outside {
    /// Папка установки «для всех» (Program Files\Hora).
    fn dir_all(&self) -> Option<PathBuf>;
    /// Папка установки «для себя».
    fn dir_user(&self) -> Option<PathBuf>;
    /// Свой файл под замком, проверенный: подпись и версия (lock_own).
    fn lock_for_admin(&self) -> Result<File, String>;
    /// Запустить себя с правами администратора (--update-apply-admin) и дождаться кода выхода.
    /// None — права не подтвердили.
    fn elevate(&self) -> Option<u32>;
    /// Поставить себя на место target (без прав администратора).
    fn replace(&self, target: &Path) -> Result<(), String>;
    /// Обновить запись в «Параметры → Приложения» для установки «для себя».
    fn register(&self, target: &Path, dir: &Path) -> Result<(), String>;
    /// Запустить программу.
    fn launch(&self, target: &Path) -> Result<(), String>;
    /// Строка в журнал программы.
    fn log(&self, msg: &str);
}

/// Настоящий «внешний мир».
struct Real;

impl Outside for Real {
    fn dir_all(&self) -> Option<PathBuf> {
        crate::setup::install_dir(true)
    }
    fn dir_user(&self) -> Option<PathBuf> {
        crate::setup::install_dir(false)
    }
    fn lock_for_admin(&self) -> Result<File, String> {
        lock_own(true).map(|v| v.lock)
    }
    fn elevate(&self) -> Option<u32> {
        crate::setup::run_elevated("--update-apply-admin")
    }
    fn replace(&self, target: &Path) -> Result<(), String> {
        replace(target)
    }
    fn register(&self, target: &Path, dir: &Path) -> Result<(), String> {
        crate::setup::register_uninstall(false, target, dir)
    }
    fn launch(&self, target: &Path) -> Result<(), String> {
        std::process::Command::new(target)
            .current_dir(target.parent().unwrap_or(Path::new(".")))
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    fn log(&self, msg: &str) {
        log(msg);
    }
}

/// Новая версия: --update-coordinator <путь к старой Hora.exe> <номер её процесса>.
pub fn coordinator(target: PathBuf, pid: u32) -> i32 {
    wait_exit(pid);
    coordinate(&target, &Real)
}

/// Шаги помощника обновления. Код выхода: 0 — программа заменена, 1 — нет (причина — в журнале).
/// Этот процесс работает с правами пользователя: в Program Files он сам не пишет никогда.
fn coordinate(target: &Path, out: &impl Outside) -> i32 {
    if !is_hora_exe(target) {
        out.log(&format!(
            "обновление: заменять можно только Hora.exe, а просили «{}» — ничего не сделано",
            target.display()
        ));
        return 1;
    }
    let dir = target.parent().unwrap_or(Path::new(""));
    let all_users = out.dir_all().map(|d| crate::setup::same_path(&d, dir)).unwrap_or(false);
    let ok = if all_users {
        // Program Files — только с правами администратора. Windows запустит с этими правами файл
        // по нашему пути, а папка — пользовательская: берём файл под замок, убеждаемся, что это
        // подписанный установщик нашей же версии, и держим замок, пока помощник не закончит.
        // (Сам помощник с правами администратора нашему замку не верит: он проверяет файл заново
        // и ставит то, что проверил, — см. apply_admin.)
        match out.lock_for_admin() {
            Ok(_lock) => match out.elevate() {
                Some(0) => true,
                Some(code) => {
                    out.log(&format!(
                        "обновление для всех: замена в Program Files не удалась (код {code}: {}) — оставлена прежняя версия",
                        apply_code_text(code)
                    ));
                    false
                }
                None => {
                    out.log("обновление для всех: права администратора не подтвердили — оставлена прежняя версия");
                    false
                }
            },
            Err(e) => {
                out.log(&format!(
                    "обновление для всех: файл обновления не прошёл проверку перед запросом прав ({e}) — оставлена прежняя версия"
                ));
                false
            }
        }
    } else {
        match out.replace(target) {
            Ok(()) => {
                if out.dir_user().map(|d| crate::setup::same_path(&d, dir)).unwrap_or(false) {
                    // новая версия в «Приложениях»; не вышло — программа всё равно обновлена
                    if let Err(e) = out.register(target, dir) {
                        out.log(&format!(
                            "обновление: программа заменена, но запись в «Приложениях» не обновилась ({e})"
                        ));
                    }
                }
                true
            }
            Err(e) => {
                out.log(&format!(
                    "обновление: заменить программу не удалось ({e}) — оставлена прежняя версия"
                ));
                false
            }
        }
    };
    // запускаем (обновлённую или, если не вышло, прежнюю) программу — без прав администратора
    if let Err(e) = out.launch(target) {
        out.log(&format!("обновление: программа после замены не запустилась ({e})"));
    }
    if ok {
        0
    } else {
        1
    }
}

/// Свой файл (скачанное обновление) под замком: подпись верна и внутри та же версия, что у
/// работающего кода — значит, по нашему пути лежит именно наш файл, а не подложенный.
/// fetch_sig — подпись можно докачать: версии до 0.8.0 включительно стирали её сразу после проверки.
fn lock_own(fetch_sig: bool) -> Result<Verified, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let sig = sig_path(&me);
    if fetch_sig && !sig.is_file() {
        let url = format!("{DOWNLOAD_PREFIX}v{}/{ASSET}.sig", env!("CARGO_PKG_VERSION"));
        crate::http::download_file(&url, &sig, 1024)?;
    }
    lock_own_at(&me, own_v4(), &PUBKEY)
}

/// Файл me под замком: подпись сходится с ключом pubkey, а версия внутри — ровно own.
/// Программа всегда передаёт свою версию и PUBKEY (см. lock_own).
fn lock_own_at(me: &Path, own: Option<[u32; 4]>, pubkey: &[u8; 72]) -> Result<Verified, String> {
    with_version(lock_verified_with(me, pubkey)?, own)
}

/// В папке установки уже стоит версия новее mine? Тогда это откат, а не обновление.
/// (Файл в Program Files обычный пользователь изменить не может — его версии верим.)
fn installed_is_newer(target: &Path, mine: Option<[u32; 4]>) -> bool {
    let installed = std::fs::read(target).ok().and_then(|d| embedded_version(&d));
    installed.zip(mine).map(|(there, mine)| there > mine).unwrap_or(false)
}

// Коды выхода помощника с правами администратора. Журнала у него нет (файл в папке пользователя
// с правами администратора открывать на запись нельзя), так что код — единственное, чем он может
// объяснить неудачу: его записывает в журнал помощник без прав (coordinate).
const APPLY_OK: i32 = 0;
const APPLY_NO_DIR: i32 = 2;
const APPLY_NO_TARGET: i32 = 3;
const APPLY_NOT_WRITTEN: i32 = 4;
const APPLY_NOT_VERIFIED: i32 = 5;
const APPLY_DOWNGRADE: i32 = 6;
const APPLY_BUSY: i32 = 7;

/// Что значит код выхода помощника с правами администратора — словами, для журнала.
fn apply_code_text(code: u32) -> &'static str {
    match code as i32 {
        APPLY_NO_DIR => "Windows не назвала папку Program Files",
        APPLY_NO_TARGET => "в папке установки нет Hora.exe",
        APPLY_NOT_WRITTEN => "не записался новый файл рядом с программой",
        APPLY_NOT_VERIFIED => "файл обновления не прошёл проверку подписи или версии",
        APPLY_DOWNGRADE => "установлена версия новее — это был бы откат",
        APPLY_BUSY => "файл программы занят, заменить его не дали",
        _ => "причина неизвестна",
    }
}

/// С правами администратора: заменить Hora.exe в папке установки «для всех» — и только её.
pub fn apply_admin() -> i32 {
    let Some(dir) = crate::setup::install_dir(true) else {
        return APPLY_NO_DIR;
    };
    let target = dir.join("Hora.exe");
    let code = apply_checked(|| lock_own(false), own_v4(), &target, REPLACE_RETRY);
    if code == APPLY_OK {
        let _ = crate::setup::register_uninstall(true, &target, &dir);
    }
    code
}

/// Шаги замены с правами администратора. Замку процесса без прав (coordinate) здесь не верим: его
/// держит программа пользователя, и пока висит запрос прав, её могли завершить, а файл подменить.
/// Поэтому свой файл берём под замок САМИ (verified), заново проверяем подпись и версию и на место
/// программы пишем ровно те байты, на которых проверена подпись, — а не читаем файл по имени ещё раз.
fn apply_checked(verified: impl FnOnce() -> Result<Verified, String>, own: Option<[u32; 4]>, target: &Path, retry: Retry) -> i32 {
    if !target.is_file() {
        return APPLY_NO_TARGET;
    }
    // в Program Files попадает только проверенное: подпись или версия не сошлись — отказ…
    let Ok(v) = verified() else { return APPLY_NOT_VERIFIED };
    // …и не старее уже установленного
    if installed_is_newer(target, own) {
        return APPLY_DOWNGRADE;
    }
    // замок v.lock жив до конца функции — на всё время записи
    match put_in_place(&v.data, target, retry) {
        Ok(()) => APPLY_OK,
        Err(PlaceError::Write(_)) => APPLY_NOT_WRITTEN,
        Err(PlaceError::Swap(_)) => APPLY_BUSY,
    }
}

// Тесты лежат отдельно — в src/update/tests.rs.
#[cfg(test)]
mod tests;
